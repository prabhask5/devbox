import type { JSX } from "preact";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import type { Act, Backend, Problem } from "./backend.ts";
import { UiContext, usePart, useUi } from "./context.ts";
import type { Asks, Begin, Ui } from "./context.ts";
import { after, later } from "./motion.ts";
import { Mech } from "./mech/Mech.tsx";
import { Artifacts, Reader } from "./pages/artifacts.tsx";
import { Dashboard } from "./pages/dashboard.tsx";
import { Devbox } from "./pages/devbox.tsx";
import { Gate } from "./pages/gate.tsx";
import { History } from "./pages/history.tsx";
import { Changes, Screen, Screens } from "./pages/screens.tsx";
import { Session } from "./pages/session.tsx";
import { ScheduleSheet } from "./pages/sheets.tsx";
import { Sessions } from "./pages/sessions.tsx";
import { Settings } from "./pages/settings.tsx";
import { Locked } from "./pages/door.tsx";
import { Broken, NoPage, OnItsWay } from "./pages/lost.tsx";
import { useLocked } from "./lock.ts";
import { GoingDown, Mismatch, PowerUp, Stage, Standby } from "./pages/stages.tsx";
import { useStore } from "./store.ts";
import type { Store } from "./store.ts";
import { NewSession } from "./ui/begin.tsx";
import { keptLook, paint } from "./viewport.ts";
import { Eyes } from "./ui/eyes.tsx";
import { Overlay } from "./ui/kit.tsx";
import { Away, Palette, Sidebar, Tabs, Warning, depth, detail } from "./ui/shell.tsx";
import { Slips, say } from "./ui/slip.tsx";
import { acting, watchPresses } from "./ui/busy.ts";

// (A phone on its side stays one: there it asks to be turned, and what is under that is not to be made anew.)
const narrow = window.matchMedia(
  "(max-width: 899px), (max-width: 999px) and (max-height: 500px) and (pointer: coarse)",
);
const dark = window.matchMedia("(prefers-color-scheme: dark)");

function useMedia(m: MediaQueryList): boolean {
  const [is, set] = useState(m.matches);
  useEffect(() => {
    // iOS shows a page it takes away by day and by night, to photograph both: what it says then is not so.
    const on = (): void => {
      if (document.visibilityState === "visible") set(m.matches);
    };
    m.addEventListener("change", on);
    document.addEventListener("visibilitychange", on);
    return () => {
      m.removeEventListener("change", on);
      document.removeEventListener("visibilitychange", on);
    };
  }, [m]);
  return is;
}

const part = (path: string, i: number): string => decodeURIComponent(path.split("/")[i] ?? "");

function page(at: string): JSX.Element {
  if (at.startsWith("/sessions/")) {
    const id = part(at, 2);
    if (part(at, 3) === "changes") return <Changes id={id} />;
    if (part(at, 3) === "screens")
      return part(at, 4) === "" ? <Screens id={id} /> : <Screen id={id} shot={part(at, 4)} />;
    return <Session id={id} />;
  }
  if (at === "/sessions") return <Sessions />;
  if (at === "/scheduled") return <Sessions first="Scheduled" />;
  if (at === "/history") return <History />;
  if (at.startsWith("/settings")) return <Settings at={part(at, 2)} />;
  if (at === "/devbox") return <Devbox />;
  if (at.startsWith("/artifacts/")) return <Reader id={at.slice(11)} />;
  if (at === "/artifacts") return <Artifacts />;
  if (at === "/") return <Dashboard />;
  return <NoPage />;
}

type How = NonNullable<Parameters<Ui["go"]>[1]>;
interface Shown {
  path: string;
  id: number;
  as: "" | "leave" | "layer push-in" | "push-out" | "pop-in" | "layer pop-out";
  /** One goes back to it: it is there whole, under the page that is taken away. */
  back?: boolean;
}

const staying = (p: Shown): boolean =>
  p.as !== "leave" && p.as !== "push-out" && !p.as.includes("pop-out");

export interface Props {
  store: Store;
  backend: Backend;
  /** What stands before every path ("/demo"), or nothing. */
  base: string;
  now?: () => number;
  onUi?: (ui: Ui) => void;
}

watchPresses();

export function App({ store, backend, base, now = Date.now, onUi }: Props): JSX.Element {
  const phone = useMedia(narrow);
  const system = useMedia(dark);
  // Until the settings are here it is what was chosen the last time.
  const chosen = useStore(store, (s) => s.settings?.look) ?? keptLook();
  const isNight = chosen === "system" ? system : chosen === "night";
  const here = (): string => location.pathname.slice(base.length) || "/";
  const count = useRef(0);
  const last = useRef<{ act: Act; why: Problem }>(undefined);
  const [shown, show] = useState<Shown[]>(() => [{ path: here(), id: 0, as: "" }]);
  const [first, open] = useState<Begin>();
  const [sheet, put] = useState<SheetOf>();
  const [palette, find] = useState(false);
  const phoneNow = useRef(phone);
  phoneNow.current = phone;

  const now_ = useRef(here());

  // Which turn of the pages is the last: what one that was overtaken still had to do is not done.
  const turns = useRef(0);
  // How far down each page was when it was left: whoever goes back stands where they were.
  const depths = useRef(new Map<string, number>());
  const turn = useCallback((path: string, how: How, again = how === "pop") => {
    if (how !== "still") {
      const left = document.querySelector(".view:not([inert]) .pg[data-scroll]");
      if (left !== null) depths.current.set(now_.current, left.scrollTop);
      if (!again) depths.current.delete(path);
    }
    now_.current = path;
    if (how === "still") {
      // The same page with another part of it open.
      show((l) => l.map((p) => (staying(p) ? { ...p, path } : p)));
      return;
    }
    const id = ++turns.current;
    if (how === "none") {
      show([{ path, id, as: "", back: again }]);
      return;
    }
    if (phoneNow.current && (how === "push" || how === "pop")) {
      show((l) => {
        // Of two pages in motion, the one that came is where the user is.
        const old = l.find(staying);
        const next: Shown =
          how === "push"
            ? { path, id, as: "layer push-in", back: again }
            : { path, id, as: "pop-in", back: again };
        if (old === undefined) return [next];
        return how === "push"
          ? [{ ...old, as: "push-out" }, next]
          : [next, { ...old, as: "layer pop-out" }];
      });
      after(how === "push" ? 480 : 440, () => {
        if (turns.current !== id) return;
        show((l) => l.filter((p) => p.id === id).map((p) => ({ ...p, as: "" })));
      });
      return;
    }
    // The next one comes while the one before still goes, so that no frame is empty and the bar's
    // mark sets off with the tap.
    show((l) => {
      const old = l.find(staying);
      const next: Shown = { path, id, as: "", back: again };
      return old === undefined ? [next] : [next, { ...old, as: "leave" }];
    });
    after(220, () => {
      if (turns.current === id) show((l) => l.filter((p) => p.id === id));
    });
  }, []);

  const newest = shown.find(staying);
  useLayoutEffect(() => {
    const top = newest?.back === true ? (depths.current.get(newest.path) ?? 0) : 0;
    if (top === 0) return;
    // What the page shows may come a moment after the page.
    const until = performance.now() + 1500;
    let frame = 0;
    const stand = (): void => {
      const pg = document.querySelector(".view:not([inert]) .pg[data-scroll]");
      if (pg !== null) pg.scrollTop = top;
      if ((pg === null || pg.scrollTop < top - 1) && performance.now() < until)
        frame = requestAnimationFrame(stand);
    };
    stand();
    const stop = (): void => {
      cancelAnimationFrame(frame);
    };
    addEventListener("pointerdown", stop, { once: true });
    addEventListener("wheel", stop, { once: true, passive: true });
    return () => {
      stop();
      removeEventListener("pointerdown", stop);
      removeEventListener("wheel", stop);
    };
  }, [newest?.id]);

  /**
   * The backend, with the last thing it refused kept, for the message about it. What is asked for twice before the
   * first is answered (a finger that trembles, a slow line) is asked for once.
   */
  const asks = useMemo<Backend>(() => {
    const b = Object.create(backend) as Backend;
    let under: { what: string; done: ReturnType<Backend["act"]> } | undefined;
    const once = async (a: Act): ReturnType<Backend["act"]> => {
      try {
        return await backend.act(a);
      } catch (e) {
        last.current = { act: a, why: e as Problem };
        throw e;
      }
    };
    b.act = (a) => {
      const what = JSON.stringify(a);
      if (under?.what === what) return under.done;
      const mine = { what, done: acting(a, once(a)) };
      under = mine;
      const over = (): void => {
        if (under === mine) under = undefined;
      };
      mine.done.then(over, over);
      return mine.done;
    };
    return b;
  }, [backend]);
  const ui = useMemo<Ui>(
    () => ({
      store,
      backend: asks,
      phone,
      now,
      go: (path, how, from) => {
        if (path === here() && how !== "none") return;
        const back = history.state as { from?: string } | null;
        if (how === "pop" && back?.from === path) history.back();
        else {
          history.pushState({ from: here() }, "", base + (path === "/" && base !== "" ? "" : path));
          turn(path, how ?? "swap");
        }
        if (from !== undefined && !phoneNow.current) rise(from);
      },
      toast: (text, o = {}) => {
        say({
          text,
          mood: o.mood ?? "good",
          ...(o.about === undefined ? {} : { about: o.about }),
          ...(o.undo === undefined
            ? { ms: 4000 }
            : { ms: 6000, line: true, button: { label: "Undo", do: o.undo } }),
        });
      },
      refused: () => {
        const l = last.current;
        const again = (): void => {
          if (l === undefined) return;
          asks.act(l.act).then(
            () => {
              ui.toast("Done.");
            },
            () => {
              ui.refused();
            },
          );
        };
        say({
          text: "That was not done.",
          about: l === undefined || l.why.code === "line" ? "Nothing was changed." : l.why.text,
          mood: "bad",
          closes: true,
          key: "refused",
          ...(l === undefined ? { ms: 6000 } : { button: { label: "Try again", do: again } }),
        });
      },
      ask: (o) => {
        put({
          id: ++count.current,
          content: (close) => <Ask {...o} close={close} />,
          name: o.title,
          width: 440,
        });
      },
      begin: (o) => {
        if (o?.later === true) {
          put({
            id: ++count.current,
            content: (close) => <ScheduleSheet close={close} />,
            name: "New session, later",
            width: 500,
          });
          return;
        }
        put(undefined);
        open(o ?? {});
      },
      sheet: (content, name, width) => {
        put(
          content === undefined
            ? undefined
            : { id: ++count.current, content, name, ...(width === undefined ? {} : { width }) },
        );
      },
      find: () => {
        find(true);
      },
    }),
    [store, asks, phone, now, base],
  );

  useEffect(() => {
    onUi?.(ui);
  }, [ui]);
  const path = shown.find(staying)?.path ?? "/";
  useEffect(() => {
    backend.look(path);
  }, [backend, path]);
  useEffect(() => {
    const move = (): void => {
      const to = here();
      const at = now_.current;
      const how: How = depth(to) < depth(at) ? "pop" : depth(to) > depth(at) ? "push" : "swap";
      turn(to, how, true);
    };
    const key = (e: KeyboardEvent): void => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        find((v) => !v);
        return;
      }
      const at = e.target;
      const types =
        at instanceof HTMLElement &&
        (at.isContentEditable || at.matches("input, textarea, select, .xterm *"));
      if (e.key === "/" && !types && !e.metaKey && !e.ctrlKey && !e.altKey) {
        e.preventDefault();
        find(true);
      }
    };
    addEventListener("popstate", move);
    addEventListener("keydown", key);
    return () => {
      removeEventListener("popstate", move);
      removeEventListener("keydown", key);
    };
  }, [base]);

  const gate = useStore(store, (s) => s.gate !== undefined);
  const [locked, unlocks] = useLocked();
  if (locked && !gate)
    return (
      <UiContext.Provider value={ui}>
        <div class={`app ${phone ? "ph" : ""}`} data-night="1">
          <Locked open={unlocks} />
        </div>
      </UiContext.Provider>
    );
  return (
    <UiContext.Provider value={ui}>
      <Frame phone={phone} night={isNight} path={path} shown={shown} />
      <div class={`app over ${phone ? "ph" : ""}`} data-night={isNight ? "1" : "0"}>
        <NewSession
          first={first}
          close={() => {
            open(undefined);
          }}
        />
        <Sheet
          of={sheet}
          close={() => {
            put(undefined);
          }}
        />
        {phone ? null : (
          <Palette
            open={palette}
            close={() => {
              find(false);
            }}
          />
        )}
        <Slips />
      </div>
    </UiContext.Provider>
  );
}

/** The question before something that cannot be undone. DevRex looks over the edge. */
function Ask({
  title,
  about,
  verb,
  mild,
  do: act,
  close,
}: Asks & { close: () => void }): JSX.Element {
  const { refused } = useUi();
  const [busy, set] = useState(false);
  return (
    <>
      <div class="peek">
        <Mech clip="keys" look={{ x: 0.4, y: 1 }} />
      </div>
      <h3>{title}</h3>
      <p class="sub2">{about}</p>
      <div class="shf asks9">
        <button
          type="button"
          class={`btn ${mild === true ? "p" : "dg"}`}
          disabled={busy}
          onClick={() => {
            set(true);
            act().then(close, () => {
              close();
              refused();
            });
          }}
        >
          {busy ? <Eyes mood="work" /> : verb}
        </button>
        <button type="button" class="btn" onClick={close}>
          Stay
        </button>
      </div>
    </>
  );
}

interface SheetOf {
  id: number;
  content: (close: () => void) => JSX.Element;
  name: string;
  width?: number;
}

/** A sheet over the page. What was in it stays while it leaves. */
function Sheet({ of, close }: { of: SheetOf | undefined; close: () => void }): JSX.Element {
  const { phone } = useUi();
  const [shown, keep] = useState(of);
  useEffect(() => {
    if (of !== undefined) keep(of);
  }, [of]);
  const s = of ?? shown;
  return (
    <Overlay
      open={of !== undefined}
      close={close}
      class="x8"
      label={s?.name ?? ""}
      {...(phone ? {} : { width: s?.width })}
    >
      {phone ? <div class="grab" /> : null}
      <div key={s?.id}>{s?.content(close)}</div>
    </Overlay>
  );
}

function Frame({
  phone,
  night,
  path,
  shown,
}: {
  phone: boolean;
  night: boolean;
  path: string;
  shown: Shown[];
}): JSX.Element {
  const line = usePart((s) => s.line);
  const seen = usePart((s) => s.seen);
  const asleep = usePart((s) => s.power.state === "asleep" || s.power.state === "stopped");
  const warned = usePart((s) => s.power.sleeps !== undefined);
  // Beside an artifact there is half a page for each, and the sidebar makes room.
  const id = path.startsWith("/sessions/") ? path.split("/")[2] : undefined;
  const artifacts = usePart((s) => s.sessions?.find((x) => x.id === id)?.artifacts.length) ?? 0;
  const rail = !phone && artifacts > 0 && path.split("/").length === 3;
  const off = line === "offline" || line === "trying";
  const shut = usePart((s) => s.gate !== undefined);
  // Behind the way in nothing can be reached, by a keyboard or a screen reader either.
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    for (const e of box.current?.querySelectorAll<HTMLElement>(
      ":scope > :is(.side, .main, .tabs, .fab)",
    ) ?? [])
      e.inert = shut;
  }, [shut]);
  useEffect(() => {
    paint(night);
  }, [night]);
  return (
    <div
      class={[
        "app",
        phone ? "ph" : "",
        phone && detail(path) ? "detail" : "",
        off ? "off" : "",
        asleep ? "zz" : "",
        warned ? "warned" : "",
        rail ? "rail" : "",
      ].join(" ")}
      data-night={night ? "1" : "0"}
      ref={box}
    >
      {phone ? null : <Sidebar path={path} />}
      <main class="main">
        <div class="views">
          {shown.map((p) => (
            <div
              class={`view ${p.as} ${p.back === true ? "back" : ""}`}
              key={p.id}
              inert={!staying(p)}
            >
              <Broken at={p.path}>{page(p.path)}</Broken>
            </div>
          ))}
        </div>
      </main>
      {phone ? <Tabs path={path} /> : null}
      <Warning />
      <Away line={line} seen={seen} />
      <Power />
    </div>
  );
}

/** The full screens over the app: asleep, powering up, and a Rex that DevRex was not tested with. */
export function Power({ editor }: { editor?: () => void }): JSX.Element | null {
  const power = usePart((s) => s.power);
  const gate = usePart((s) => s.gate);
  const { backend, phone, store } = useUi();
  const known = usePart((s) => s.seen > 0 || s.power.state !== "unknown");
  const [stay, keep] = useState(false);
  const [was, saw] = useState(power.state);
  const wake = (): void => {
    void backend.act({ do: "wake" });
  };
  // Ready stands for a moment, and then the app comes through it. Known while this is drawn: one
  // frame without the screen would begin it anew.
  if (was !== power.state) {
    saw(power.state);
    keep(was === "waking" && power.state === "awake");
  }
  useEffect(
    () =>
      stay
        ? later(1700 + 480, () => {
            keep(false);
          })
        : undefined,
    [stay],
  );
  // How the wake ended: its last word and "awake" may come at once, and only the second is drawn.
  const last = useRef(power.wake);
  useLayoutEffect(() => {
    const hear = (): void => {
      last.current = store.state.power.wake ?? last.current;
    };
    hear();
    return store.on(hear);
  }, [store]);
  if (gate !== undefined) return <Gate at={gate} />;
  if (!known) return <OnItsWay />;
  if (power.mismatch !== undefined) return <Mismatch {...power.mismatch} />;
  if (power.state === "waking" && power.wake !== undefined)
    return (
      <div class="opens still9" key="up">
        <PowerUp wake={power.wake} retry={wake} editor={editor !== undefined} />
      </div>
    );
  if (power.state === "stopping" && power.down !== undefined)
    return <GoingDown down={power.down} wake={wake} />;
  if (stay && last.current !== undefined)
    return (
      <div class="opens" key="up">
        <PowerUp wake={{ ...last.current, phase: 5, part: 0 }} retry={wake} />
      </div>
    );
  if (editor !== undefined && power.state === "awake") return <Opens open={editor} />;
  if ((!phone || editor !== undefined) && (power.state === "asleep" || power.state === "stopped"))
    return <Standby power={power} wake={wake} />;
  return null;
}

/** devbox is awake and somebody is in: on to the editor. */
function Opens({ open }: { open: () => void }): JSX.Element {
  useEffect(open, []);
  return <Stage clip="ready" title="Opening the editor" about="One moment." done={1} />;
}

/** The card that was pressed grows into the page. */
function rise(from: DOMRect): void {
  const main = document.querySelector(".main")?.getBoundingClientRect();
  if (main === undefined) return;
  const f = document.createElement("div");
  f.className = "flip";
  const to = (x: number, y: number, w: number, h: number): void => {
    Object.assign(f.style, {
      left: `${String(x)}px`,
      top: `${String(y)}px`,
      width: `${String(w)}px`,
      height: `${String(h)}px`,
    });
  };
  to(from.left, from.top, from.width, from.height);
  document.querySelector(".app")?.append(f);
  f.getBoundingClientRect(); // laid out where it starts, so that it moves
  to(main.left + 22, main.top + 92, main.width - 50, main.height - 118);
  after(480, () => {
    f.style.opacity = "0";
  });
  after(980, () => {
    f.remove();
  });
}
