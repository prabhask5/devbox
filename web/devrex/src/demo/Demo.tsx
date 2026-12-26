import type { JSX } from "preact";
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { App } from "../App.tsx";
import type { Ui } from "../context.ts";
import { setRate } from "../motion.ts";
import { CATALOG } from "./catalog.ts";
import type { Entry, Id } from "./catalog.ts";
import { PLAYS } from "./moments.tsx";
import type { Stagehand } from "./moments.tsx";
import { leaveDemo } from "./on.ts";
import { World, now } from "./world.ts";
import "./demo.css";

type Look = "night" | "day";
type Of = "website" | "phone";
type Item = Entry & { id: Id };
const ALL: readonly Item[] = CATALOG;
const narrow = window.matchMedia("(max-width: 760px)");
const shownOn = (of: Of): Item[] => ALL.filter((m) => m.only === undefined || m.only === of);
const over = new Error("another moment");
const start = (e: HTMLElement): { x: number; y: number } => {
  const r = e.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
};

/** A moment that presses what is not there shows something else than it says: the tests hear of it. */
const missed = (selector: string, text = ""): void => {
  // eslint-disable-next-line no-console -- what the tests listen for
  console.error(`the demo finds nothing at ${selector} ${text}`);
};

/** What plays in a window: the app with invented work, and one moment of it at a time. */
interface Player {
  play: (id: Id | undefined, done?: () => void) => void;
  slow: (rate: number) => void;
  look: (l: Look) => void;
}
declare global {
  interface Window {
    /** The demo's player, for the bar of the window around it and for the tests. */
    devrexDemo?: Player;
  }
}

/** The app, with a world of its own and a hand that presses things in it. */
function Stage({ ready }: { ready: (p: Player) => void }): JSX.Element {
  const world = useMemo(() => new World(), []);
  const ui = useRef<Ui>(undefined);
  const run = useRef(0);
  const rate = useRef(1);
  const [cover, show] = useState<JSX.Element>();
  const [look, pick] = useState<Look>("night");

  const press = (e: HTMLElement): void => {
    const { x, y } = start(e);
    const ring = document.createElement("i");
    ring.className = "tapr";
    ring.style.left = `${String(x)}px`;
    ring.style.top = `${String(y)}px`;
    document.body.append(ring);
    setTimeout(() => {
      ring.remove();
    }, 600 / rate.current);
  };
  const play: Player["play"] = (id, done) => {
    const mine = ++run.current;
    show(undefined);
    world.reset();
    ui.current?.sheet(undefined, "");
    delete document.documentElement.dataset.demo;
    if (id === undefined) return;
    // Says when a moment is over, for whoever watches them one after another.
    document.documentElement.dataset.demo = "plays";
    // A press whose button is not there yet, in a browser under load: the moment waits for it.
    let pressing: Promise<void> = Promise.resolve();
    const wait = async (ms: number): Promise<void> => {
      await pressing;
      await new Promise<void>((yes, no) => {
        setTimeout(() => {
          // What was done before is on the page by the next frame, however fast this plays.
          requestAnimationFrame(() => {
            if (run.current === mine) yes();
            else no(over);
          });
        }, ms / rate.current);
      });
    };
    const find = (selector: string, text?: string): HTMLElement | undefined =>
      [...document.querySelectorAll<HTMLElement>(selector)].find(
        (e) =>
          (text === undefined || e.textContent.trim() === text) &&
          e.closest(".push-out, .leave, .ov.out") === null,
      );
    const hand: Stagehand = {
      world,
      phone: narrow.matches,
      ui: () => {
        if (ui.current === undefined) throw over;
        return ui.current;
      },
      wait,
      over: async (ms, f) => {
        const t0 = performance.now();
        for (;;) {
          const p = Math.min(1, ((performance.now() - t0) * rate.current) / ms);
          f(p);
          if (p >= 1) return;
          await new Promise((r) => requestAnimationFrame(r));
          if (run.current !== mine) throw over;
        }
      },
      put: (path) => {
        history.replaceState({}, "", `/demo${path === "/" ? "" : path}${frame}#${id}`);
        ui.current?.go(path, "none");
      },
      tap: (selector, text) => {
        const e = find(selector, text);
        if (e === undefined) {
          pressing = pressing.then(async () => {
            for (let i = 0; i < 100 && find(selector, text) === undefined; i++) {
              if (run.current !== mine) return;
              await new Promise((yes) => setTimeout(yes, 50));
            }
            if (find(selector, text) === undefined) missed(selector, text);
            else hand.tap(selector, text);
          });
          return;
        }
        press(e);
        e.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, ...at(e) }));
        e.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, ...at(e) }));
        e.click();
      },
      choose: (selector, value) => {
        const e = find(selector);
        if (!(e instanceof HTMLSelectElement)) {
          missed(selector, value);
          return;
        }
        // The list itself is the system's: only what comes of it can be shown.
        press(e.parentElement ?? e);
        e.value = value;
        e.dispatchEvent(new Event("change", { bubbles: true }));
      },
      drag: async (selector, by, ms) => {
        const e = find(selector);
        if (e === undefined) {
          missed(selector);
          return;
        }
        const from = start(e);
        // The part that listens holds the pointer itself; there is no real one to hold here.
        const to = e.closest<HTMLElement>("[role=slider], [role=separator]") ?? e;
        to.setPointerCapture = () => undefined;
        const send = (type: string, p: number): void => {
          const ease = p < 0.5 ? 2 * p * p : 1 - (-2 * p + 2) ** 2 / 2;
          to.dispatchEvent(
            new PointerEvent(type, {
              bubbles: true,
              clientX: from.x + by.x * ease,
              clientY: from.y + by.y * ease,
            }),
          );
        };
        press(e);
        send("pointerdown", 0);
        await hand.over(ms, (p) => {
          send("pointermove", p);
        });
        send("pointerup", 1);
      },
      type: async (selector, text, fast = 30) => {
        let e = find(selector);
        for (let i = 0; e === undefined && i < 20; i++) {
          await wait(50);
          e = find(selector);
        }
        if (!(e instanceof HTMLInputElement || e instanceof HTMLTextAreaElement)) {
          missed(selector);
          return;
        }
        // What is there and stays is not typed again.
        const from = text.startsWith(e.value) ? e.value.length : 0;
        for (let i = from; i <= text.length; i++) {
          e.value = text.slice(0, i);
          e.setSelectionRange(i, i);
          e.dispatchEvent(new InputEvent("input", { bubbles: true }));
          await wait(1000 / fast);
        }
      },
      see: (selector, room = 120) => {
        const e = find(selector);
        const box = e?.closest<HTMLElement>(".dsc, .msgs, .pg");
        if (e === undefined || box == null) return;
        const top = e.getBoundingClientRect().top - box.getBoundingClientRect().top;
        box.scrollTo({ top: box.scrollTop + top - room, behavior: "smooth" });
      },
      show,
    };
    PLAYS[id](hand).then(
      () => {
        if (run.current !== mine) return;
        document.documentElement.dataset.demo = "over";
        done?.();
      },
      (e: unknown) => {
        if (e !== over) throw e;
      },
    );
  };
  useEffect(() => {
    const p: Player = {
      play,
      slow: (r) => {
        rate.current = r;
        world.rate = r;
        setRate(r);
      },
      look: pick,
    };
    window.devrexDemo = p;
    ready(p);
  }, []);
  return (
    <App
      store={world.store}
      backend={world}
      base="/demo"
      now={now}
      look={look}
      over={cover}
      onUi={(u) => {
        ui.current = u;
      }}
    />
  );
}
const at = (e: HTMLElement): { clientX: number; clientY: number } => {
  const { x, y } = start(e);
  return { clientX: x, clientY: y };
};

/** The window inside the demo that shows the phone on a computer has no bar of its own. */
const framed = new URLSearchParams(location.search).has("frame");
const frame = framed ? "?frame" : "";

/** DevRex with invented work, and a bar on top that shows everything it can look like. */
export default function Demo(): JSX.Element {
  return framed ? <Stage ready={() => undefined} /> : <Around />;
}

function Around(): JSX.Element {
  const small = narrow.matches;
  const [of, turn] = useState<Of>(small ? "phone" : "website");
  const [playing, set] = useState<Item>();
  const [film, roll] = useState(false);
  const [list, open] = useState(false);
  const [slow, slower] = useState(false);
  const [look, pick] = useState<Look>("night");
  const player = useRef<Player>(undefined);
  const next = useRef<{ id: Id | undefined; film: boolean }>(undefined);
  const state = useRef({ of, film, slow, look });
  state.current = { of, film, slow, look };

  const begin = (m: Item | undefined, all: boolean, on: Of = state.current.of): void => {
    open(false);
    set(m);
    roll(all);
    next.current = { id: m?.id, film: all };
    if (on !== state.current.of) {
      // The other window plays it as soon as it is there.
      player.current?.play(undefined);
      player.current = undefined;
      turn(on);
      return;
    }
    go();
  };
  const go = (): void => {
    const p = player.current;
    const n = next.current;
    if (p === undefined || n === undefined) return;
    next.current = undefined;
    p.slow(state.current.slow ? 0.25 : 1);
    p.look(state.current.look);
    if (!small) {
      const hash = n.id === undefined ? "" : `#${n.id}`;
      history.replaceState(history.state, "", location.pathname + location.search + hash);
    }
    p.play(n.id, () => {
      if (!state.current.film) return;
      // The film: every moment, and on a computer the phone's after the website's.
      const l = shownOn(state.current.of);
      const after = l[l.findIndex((x) => x.id === n.id) + 1];
      if (after !== undefined) begin(after, true);
      else if (state.current.of === "website") begin(shownOn("phone")[0], true, "phone");
      else roll(false);
    });
  };
  const ready = (p: Player): void => {
    player.current = p;
    next.current ??= { id: undefined, film: false };
    go();
  };
  const mine = shownOn(of);
  const step = (by: number): void => {
    const i =
      playing === undefined ? (by > 0 ? -1 : 0) : mine.findIndex((x) => x.id === playing.id);
    begin(mine[(i + by + mine.length) % mine.length], film);
  };
  useEffect(() => {
    const id = location.hash.slice(1);
    const first = ALL.find((x) => x.id === id);
    if (first !== undefined) {
      const on = first.only ?? of;
      next.current = { id: first.id, film: false };
      set(first);
      if (on !== of && !small) turn(on);
      else go();
    }
  }, []);
  useEffect(() => {
    const key = (e: KeyboardEvent): void => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      if (e.key === "ArrowRight") step(1);
      if (e.key === "ArrowLeft") step(-1);
    };
    addEventListener("keydown", key);
    return () => {
      removeEventListener("keydown", key);
    };
  }, [playing, film, of]);
  useEffect(() => {
    document.documentElement.classList.toggle("tells", playing !== undefined);
  }, [playing]);

  const at = playing === undefined ? -1 : mine.findIndex((x) => x.id === playing.id);
  const groups = [...new Set(ALL.map((x) => x.group))];
  return (
    <>
      <header class="demobar">
        <div class="row8">
          <span class="dl">
            <b>Demo</b>
            <span class="dn8">
              {playing === undefined
                ? "Invented work. Nothing here reaches devbox."
                : playing.title}
            </span>
          </span>
          {small ? null : (
            <span class="of8">
              {(["website", "phone"] as const).map((x) => (
                <button
                  key={x}
                  type="button"
                  aria-pressed={x === of}
                  onClick={() => {
                    if (x === of) return;
                    begin(
                      playing?.only === undefined || playing.only === x ? playing : undefined,
                      false,
                      x,
                    );
                  }}
                >
                  {x === "website" ? "Website" : "Phone"}
                </button>
              ))}
            </span>
          )}
          <button
            type="button"
            class={film ? "film on" : "film"}
            onClick={() => {
              if (film) {
                roll(false);
                state.current.film = false;
              } else begin(playing !== undefined && at >= 0 ? playing : mine[0], true);
            }}
          >
            {film ? "Stop" : "Play all"}
          </button>
          <button
            type="button"
            aria-label="The one before"
            onClick={() => {
              step(-1);
            }}
          >
            ‹
          </button>
          <button
            type="button"
            class="show"
            aria-expanded={list}
            onClick={() => {
              open(!list);
            }}
          >
            Show…
          </button>
          <button
            type="button"
            aria-label="The next one"
            onClick={() => {
              step(1);
            }}
          >
            ›
          </button>
          {playing === undefined ? null : (
            <button
              type="button"
              onClick={() => {
                begin(playing, film);
              }}
            >
              Again
            </button>
          )}
          <button
            type="button"
            aria-pressed={slow}
            onClick={() => {
              slower(!slow);
              player.current?.slow(slow ? 1 : 0.25);
            }}
          >
            Slow
          </button>
          <button
            type="button"
            onClick={() => {
              const l = look === "night" ? "day" : "night";
              pick(l);
              player.current?.look(l);
            }}
          >
            {look === "night" ? "Day" : "Night"}
          </button>
          <button type="button" class="exit" onClick={leaveDemo}>
            Exit
          </button>
        </div>
        {playing === undefined ? null : (
          <p class="tell">
            <b>
              {at + 1} of {mine.length}
            </b>
            <span>{playing.note}</span>
            {playing.timing.length === 0 ? null : <em>{playing.timing.join(" · ")}</em>}
          </p>
        )}
        {film ? (
          <i class="far" style={{ width: `${String(((at + 1) / mine.length) * 100)}%` }} />
        ) : null}
      </header>
      {of === "phone" && !small ? <Phone ready={ready} /> : <Stage key="here" ready={ready} />}
      {list ? (
        <nav class="demolist" aria-label="Everything DevRex can look like">
          <button
            type="button"
            class="free"
            onClick={() => {
              begin(undefined, false);
            }}
          >
            <b>Just use it</b>
          </button>
          {groups.map((g) => {
            const l = ALL.filter((x) => x.group === g && (!small || x.only !== "website"));
            return l.length === 0 ? null : (
              <section key={g}>
                <h2>{g}</h2>
                {l.map((x) => (
                  <button
                    key={x.id}
                    type="button"
                    aria-current={x.id === playing?.id}
                    onClick={() => {
                      begin(x, false, small ? "phone" : (x.only ?? of));
                    }}
                  >
                    <b>{x.title}</b>
                    <em>
                      {x.kind}
                      {x.only === undefined || small ? "" : `, ${x.only}`}
                    </em>
                    <span>{x.note}</span>
                  </button>
                ))}
              </section>
            );
          })}
        </nav>
      ) : null}
    </>
  );
}

/** The phone's layout on a computer: the same app in a window as wide as an iPhone. */
function Phone({ ready }: { ready: (p: Player) => void }): JSX.Element {
  const box = useRef<HTMLIFrameElement>(null);
  useEffect(() => {
    let id = 0;
    const look = (): void => {
      const p = box.current?.contentWindow?.devrexDemo;
      if (p === undefined) id = requestAnimationFrame(look);
      else ready(p);
    };
    look();
    return () => {
      cancelAnimationFrame(id);
    };
  }, []);
  return (
    <div class="desk8">
      <iframe ref={box} src="/demo?frame" title="DevRex on a phone" />
    </div>
  );
}
