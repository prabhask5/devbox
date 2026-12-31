// The demo: the whole app over an invented devbox (world.ts), and journeys through it (journeys.ts)
// that play by themselves. It is a mode of this tab, and reaches nothing of anybody's.
import { render } from "preact";
import type { JSX } from "preact";
import { createPortal } from "preact/compat";
import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import { App } from "../App.tsx";
import { arrive } from "../arrival.ts";
import type { Ui } from "../context.ts";
import { dropLock } from "../lock.ts";
import { ICON } from "../ui/icons.tsx";
import { silence } from "../ui/slip.tsx";
import { Bar } from "./bar.tsx";
import { setPace, wind } from "./clock.ts";
import "./demo.css";
import { Hand, keyboardDown } from "./hand.ts";
import { journeys } from "./journeys.tsx";
import { keep, read } from "./kept.ts";
import { leaveDemo } from "./on.ts";
import { Player } from "./player.ts";
import type { Card as Says } from "./player.ts";
import { Dot, Sign, useAsked, useSign } from "./sign.tsx";
import { World, now } from "./world.ts";
import type { Push } from "./world.ts";
import type { State } from "../store.ts";

declare global {
  interface Window {
    /** The player, and how fast it goes: for the tests, and for lengths.ts. */
    journeys?: Player;
    journeysPace?: (to: number) => void;
    /** What it shows, for the test that has the live app show the same (twin.spec.ts). */
    demoWorld?: { state: () => State; read: (path: string) => Promise<unknown> };
  }
}

const all = journeys();
/** The bar stays folded or open from one journey to the next. */
const FOLDED = "devrex-demo-folded";

/** Lies over everything, the app's own sheets too. */
const layer = document.createElement("div");
layer.className = "demo-layer";

export default function start(root: HTMLElement): void {
  wind();
  document.body.append(layer);
  // What it links to is invented, and some of it may be somebody's.
  document.addEventListener(
    "click",
    (e) => {
      const a = e.target instanceof Element ? e.target.closest("a") : null;
      if (a === null || a.origin === location.origin || a.href === "") return;
      e.preventDefault();
    },
    true,
  );
  // A press of the finger is none of a person's, and only those may copy.
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: () => Promise.resolve(), readText: () => Promise.resolve("pnpm test") },
  });
  // The hand's own pointer is none that can be held.
  Element.prototype.setPointerCapture = () => undefined;
  Element.prototype.releasePointerCapture = () => undefined;
  render(<Demo />, root);
}

function Demo(): JSX.Element {
  const [turn, again] = useState(0);
  const [, draw] = useState(0);
  const [listed, list] = useState(false);
  const [opened, sign] = useSign();
  const asked = useAsked();
  const signed = opened || asked;
  const [folded, setFolded] = useState(() => read<boolean>(FOLDED) === true);
  const fold = (now: boolean): void => {
    setFolded(now);
    keep(FOLDED, now);
  };
  const [rung, ring] = useState<Push & { n: number }>();
  const finger = useRef<HTMLSpanElement>(null);
  const ui = useRef<Ui>(undefined);
  const world = useRef<World>(undefined);
  world.current ??= new World();
  const w = world.current;

  /** The page is there from the start, as after a reload. */
  const anew = useCallback((to: string) => {
    history.replaceState({}, "", `/demo${to === "/" ? "" : to}`);
    silence();
    // The app of before is not the one that is asked next.
    ui.current = undefined;
    again((n) => n + 1);
  }, []);
  w.anew = anew;
  w.rings = (p) => {
    ring((had) => (p === undefined ? undefined : { ...p, n: (had?.n ?? 0) + 1 }));
  };
  w.ui = () => ui.current;
  w.showDemo = () => {
    sign(true);
  };

  const player = useRef<Player>(undefined);
  player.current ??= new Player({
    journeys: all,
    hand: new Hand(
      () => w,
      () => finger.current,
    ),
    anew: (j) => {
      dropLock();
      ring(undefined);
      w.reset();
      j.first?.(w);
      anew(j.to ?? "/");
      return w;
    },
    changed: () => {
      draw((n) => n + 1);
    },
    ended: () => {
      list(true);
    },
  });
  const play = player.current;
  const is = play.playing;
  useEffect(() => {
    window.journeys = play;
    window.journeysPace = setPace;
    window.demoWorld = {
      state: () => w.store.state,
      read: (path) => w.read(path),
    };
  }, []);
  // What is typed meanwhile is not for the page: the space bar is a touch, and nothing else counts.
  useEffect(() => {
    if (is === undefined) return;
    const typed = (e: KeyboardEvent): void => {
      if (!e.isTrusted || e.metaKey || e.ctrlKey || e.altKey || e.key === "Tab") return;
      if (e.target instanceof Element && e.target.closest(".demo-bar") !== null) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === " " && !e.repeat) play.stand(play.playing?.held !== true);
    };
    addEventListener("keydown", typed, true);
    const up = keyboardDown();
    return () => {
      up();
      removeEventListener("keydown", typed, true);
    };
  }, [is === undefined]);
  // What a journey showed of night and day was not its viewer's choice, who has it back now.
  useEffect(() => {
    w.plays = is !== undefined;
    if (!w.plays && w.store.state.settings?.look !== w.viewers) w.settings({ look: w.viewers });
  }, [is === undefined]);
  const begin = (journey: number, part?: number): void => {
    list(false);
    play.start(journey, part);
  };
  return (
    <>
      <App
        key={turn}
        store={w.store}
        backend={w}
        base="/demo"
        now={now}
        onUi={(u) => {
          ui.current = u;
        }}
      />
      {createPortal(
        <>
          {rung === undefined ? null : (
            <Rings
              key={rung.n}
              p={rung}
              open={() => {
                ring(undefined);
                ui.current?.go(arrive(w, w.store, rung.path));
              }}
            />
          )}
          <span class="finger" ref={finger} />
          <Dot
            name={is === undefined ? "Demo" : "Open the bar"}
            there={is === undefined ? !signed && !listed : folded}
            open={() => {
              if (is === undefined) sign(true);
              else fold(false);
            }}
          />
          {is === undefined ? (
            <>
              {listed ? (
                <List
                  begin={begin}
                  close={() => {
                    list(false);
                  }}
                />
              ) : null}
              <Sign
                open={signed && !listed}
                code={asked ? w.passcode : undefined}
                journeys={() => {
                  sign(false);
                  list(true);
                }}
                exit={leaveDemo}
                away={() => {
                  sign(false);
                }}
              />
            </>
          ) : (
            <>
              <button
                type="button"
                class="demo-pane"
                aria-label={is.held ? "Go on, on the page" : "Stand still, on the page"}
                tabIndex={-1}
                onClick={() => {
                  play.stand(!is.held);
                }}
              >
                <span data-on={is.held ? "" : undefined}>Touch to go on</span>
              </button>
              <Card now={is.card} />
              <Bar
                player={play}
                playing={is}
                says={all[is.journey]?.steps[play.at()]?.says ?? ""}
                folded={folded}
                fold={fold}
              />
            </>
          )}
        </>,
        layer,
      )}
    </>
  );
}

/** Lies over the page while it is brought to where it goes on, and for a moment longer. */
function Card({ now: is }: { now: Says | undefined }): JSX.Element {
  // What it said is there while it goes.
  const last = useRef(is);
  last.current = is ?? last.current;
  const it = last.current;
  return (
    <div
      class="demo-card"
      data-on={is === undefined ? undefined : ""}
      aria-hidden={is === undefined}
    >
      {it === undefined ? null : (
        <div>
          <h1>{it.name}</h1>
          <hr />
          <p>{it.says}</p>
        </div>
      )}
    </div>
  );
}

function List({
  begin,
  close,
}: {
  begin: (journey: number, part?: number) => void;
  close: () => void;
}): JSX.Element {
  const at = useRef<HTMLElement>(null);
  const left = Player.left();
  const on = left === undefined ? undefined : all[left.journey];
  useEffect(() => {
    at.current?.focus({ preventScroll: true });
    // It stands where every page does: on a computer beside the sidebar, which goes on leading.
    const place = (): void => {
      const main = document.querySelector("#app .main")?.getBoundingClientRect();
      at.current?.style.setProperty("left", `${String(main?.left ?? 0)}px`);
    };
    place();
    addEventListener("resize", place);
    const beside = (e: Event): void => {
      if (e.isTrusted && !(e.target instanceof Element && e.target.closest(".demo-layer") !== null))
        close();
    };
    addEventListener("pointerdown", beside, true);
    return () => {
      removeEventListener("resize", place);
      removeEventListener("pointerdown", beside, true);
    };
  }, []);
  return (
    <section
      class="demo-list"
      ref={at}
      tabIndex={-1}
      aria-label="Journeys"
      onKeyDown={(e) => {
        if (e.key === "Escape") close();
      }}
    >
      <header>
        <h1>Journeys</h1>
        <button type="button" class="shut" onClick={close}>
          Close
        </button>
      </header>
      <p>
        All of DevRex, as you would come by it. They play by themselves. Touch the page, and it
        stands still.
      </p>
      <button
        type="button"
        class="btn9 p"
        onClick={() => {
          begin(0);
        }}
      >
        {ICON.play}Play all
      </button>
      {left === undefined || on === undefined ? null : (
        <button
          type="button"
          class="btn9"
          onClick={() => {
            begin(left.journey, left.part);
          }}
        >
          Go on with {left.journey + 1}, {on.name}
        </button>
      )}
      <ol>
        {all.map((j, i) => (
          <li key={j.id}>
            <button
              type="button"
              onClick={() => {
                begin(i);
              }}
            >
              <b>{i + 1}</b>
              <span>
                {j.name}
                <small>{j.says}</small>
              </span>
            </button>
          </li>
        ))}
      </ol>
    </section>
  );
}

/** A notification as an iPhone shows it over whatever is open. */
const Rings = ({ p, open }: { p: Push; open: () => void }): JSX.Element => (
  <button type="button" class="rings" onClick={open}>
    <img src="/demo/icon-night-192.png" alt="" width="40" height="40" />
    <span>
      <b>{p.title}</b>
      <time>now</time>
      <span>{p.body}</span>
    </span>
  </button>
);
