import type { JSX } from "preact";
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { App } from "../App.tsx";
import type { Ui } from "../context.ts";
import { setRate } from "../motion.ts";
import { MOMENTS } from "./moments.ts";
import type { Moment, Stagehand } from "./moments.ts";
import { World, now } from "./world.ts";
import { leaveDemo } from "./on.ts";
import "./demo.css";

/** DevRex with invented work, and a bar on top that shows everything it can look like. */
export default function Demo(): JSX.Element {
  const world = useMemo(() => new World(), []);
  const ui = useRef<Ui>(undefined);
  const run = useRef(0);
  const [playing, play] = useState<Moment>();
  const [list, open] = useState(false);
  const [slow, set] = useState(1);
  const [look, pick] = useState<"night" | "day">("night");
  useEffect(() => {
    setRate(slow);
  }, [slow]);

  const start = (moment: Moment | undefined): void => {
    open(false);
    play(moment);
    if (moment === undefined) {
      run.current++;
      world.reset();
      return;
    }
    history.replaceState(history.state, "", `${location.pathname}#${moment.id}`);
    const id = ++run.current;
    const over = new Error("another moment");
    const hand: Stagehand = {
      world,
      ui: () => {
        if (ui.current === undefined) throw over;
        return ui.current;
      },
      wait: (ms) =>
        new Promise((done, no) => {
          setTimeout(() => {
            if (run.current === id) done();
            else no(over);
          }, ms / slow);
        }),
      put: (path) => {
        history.replaceState({}, "", `/demo${path === "/" ? "" : path}#${moment.id}`);
        ui.current?.go(path, "none");
      },
      tap: (selector, text) => {
        const e = [...document.querySelectorAll<HTMLElement>(selector)].find(
          (x) => text === undefined || x.textContent.trim() === text,
        );
        if (e === undefined) return;
        const r = e.getBoundingClientRect();
        const ring = document.createElement("i");
        ring.className = "tapr";
        Object.assign(ring.style, {
          left: `${String(r.left + r.width / 2)}px`,
          top: `${String(r.top + r.height / 2)}px`,
        });
        document.body.append(ring);
        setTimeout(() => {
          ring.remove();
        }, 600 / slow);
        e.click();
      },
      type: async (selector, text) => {
        const e = document.querySelector<HTMLInputElement | HTMLTextAreaElement>(selector);
        if (e === null) return;
        for (let i = text === "" ? 0 : 1; i <= text.length; i++) {
          e.value = text.slice(0, i);
          e.dispatchEvent(new InputEvent("input", { bubbles: true }));
          await hand.wait(33);
        }
      },
    };
    world.reset();
    // Says when a moment is over, for whoever watches them one after another.
    document.documentElement.dataset.demo = "plays";
    moment
      .play(hand)
      .then(() => {
        if (run.current === id) document.documentElement.dataset.demo = "over";
      })
      .catch((e: unknown) => {
        if (e !== over) throw e;
      });
  };
  const step = (by: number): void => {
    const phone = window.matchMedia("(max-width: 760px)").matches;
    const all = MOMENTS.filter(
      (x) => x.only === undefined || x.only === (phone ? "phone" : "website"),
    );
    const at = playing === undefined ? -1 : all.findIndex((x) => x.id === playing.id);
    start(all[(at + by + all.length) % all.length]);
  };
  useEffect(() => {
    const id = location.hash.slice(1);
    const first = MOMENTS.find((x) => x.id === id);
    if (first !== undefined) start(first);
    const key = (e: KeyboardEvent): void => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      if (e.key === "ArrowRight") step(1);
      if (e.key === "ArrowLeft") step(-1);
    };
    addEventListener("keydown", key);
    return () => {
      removeEventListener("keydown", key);
    };
  }, [playing, slow]);

  const groups = [...new Set(MOMENTS.map((x) => x.group))];
  return (
    <>
      <header class="demobar">
        <span class="dl">
          <b>Demo</b>
          <span class="dn8">
            {playing === undefined
              ? "Invented work. Nothing here reaches devbox."
              : `${playing.group}: ${playing.title}`}
          </span>
        </span>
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
              start(playing);
            }}
          >
            Again
          </button>
        )}
        <button
          type="button"
          aria-pressed={slow !== 1}
          onClick={() => {
            set(slow === 1 ? 0.25 : 1);
          }}
        >
          Slow
        </button>
        <button
          type="button"
          onClick={() => {
            pick(look === "night" ? "day" : "night");
          }}
        >
          {look === "night" ? "Day" : "Night"}
        </button>
        <button type="button" class="exit" onClick={leaveDemo}>
          Exit
        </button>
      </header>
      <App
        store={world.store}
        backend={world}
        base="/demo"
        now={now}
        look={look}
        onUi={(u) => {
          ui.current = u;
        }}
      />
      {list ? (
        <nav class="demolist" aria-label="Everything DevRex can look like">
          <button
            type="button"
            class="free"
            onClick={() => {
              start(undefined);
            }}
          >
            Just use it
          </button>
          {groups.map((g) => (
            <section key={g}>
              <h2>{g}</h2>
              {MOMENTS.filter((x) => x.group === g).map((x) => (
                <button
                  key={x.id}
                  type="button"
                  aria-current={x.id === playing?.id}
                  onClick={() => {
                    start(x);
                  }}
                >
                  <b>{x.title}</b>
                  <em>
                    {x.kind}
                    {x.only === undefined ? "" : `, ${x.only}`}
                  </em>
                  <span>{x.note}</span>
                </button>
              ))}
            </section>
          ))}
        </nav>
      ) : null}
    </>
  );
}
