import type { ComponentChildren, JSX } from "preact";
import { useCallback, useEffect, useMemo, useRef, useState } from "preact/hooks";
import type { Backend } from "./backend.ts";
import { UiContext, useNow, usePart, useUi } from "./context.ts";
import type { Begin, Toast, Ui } from "./context.ts";
import { after } from "./motion.ts";
import { Artifacts, Reader } from "./pages/artifacts.tsx";
import { Dashboard } from "./pages/dashboard.tsx";
import { Devbox } from "./pages/devbox.tsx";
import { Gate } from "./pages/gate.tsx";
import { History } from "./pages/history.tsx";
import { PullOne, Pulls } from "./pages/pulls.tsx";
import { RunOne, Runs } from "./pages/runs.tsx";
import { Changes, Screen, Screens } from "./pages/screens.tsx";
import { Session } from "./pages/session.tsx";
import { ScheduleSheet } from "./pages/sheets.tsx";
import { Sessions } from "./pages/sessions.tsx";
import { Settings } from "./pages/settings.tsx";
import { GoingDown, Mismatch, PowerUp, Stage, Standby } from "./pages/stages.tsx";
import type { Store } from "./store.ts";
import { span } from "./text.ts";
import { NewSession } from "./ui/begin.tsx";
import { Overlay } from "./ui/kit.tsx";
import { Roar } from "./ui/roar.tsx";
import type { Merging } from "./ui/roar.tsx";
import {
  LinePill,
  Offline,
  Palette,
  Sidebar,
  Tabs,
  Toasts,
  Warning,
  depth,
  detail,
} from "./ui/shell.tsx";

const narrow = window.matchMedia("(max-width: 760px)");
const dark = window.matchMedia("(prefers-color-scheme: dark)");

function useMedia(m: MediaQueryList): boolean {
  const [is, set] = useState(m.matches);
  useEffect(() => {
    const on = (): void => {
      set(m.matches);
    };
    m.addEventListener("change", on);
    return () => {
      m.removeEventListener("change", on);
    };
  }, [m]);
  return is;
}

const part = (path: string, i: number): string => decodeURIComponent(path.split("/")[i] ?? "");

function page(path: string, phone: boolean): JSX.Element {
  const at = path.split("?")[0] ?? "/";
  if (at.startsWith("/sessions/")) {
    const id = part(at, 2);
    if (part(at, 3) === "changes") return <Changes id={id} />;
    if (part(at, 3) === "screens")
      return part(at, 4) === "" ? <Screens id={id} /> : <Screen id={id} shot={part(at, 4)} />;
    return <Session id={id} />;
  }
  if (at === "/sessions") return <Sessions />;
  if (at === "/scheduled") return <Sessions first="Scheduled" />;
  if (at === "/history") return phone ? <Sessions first="History" /> : <History />;
  if (at.startsWith("/settings")) return <Settings at={part(at, 2)} />;
  if (at === "/devbox") return <Devbox />;
  if (at.startsWith("/artifacts/")) return <Reader id={at.slice(11)} />;
  if (at === "/artifacts") return <Artifacts />;
  // Pull requests and runs are the phone's; on a computer there is the dashboard itself.
  if (at.startsWith("/pulls/"))
    return (
      <PullOne
        repo={part(at, 2)}
        n={Number(part(at, 3))}
        {...(path.endsWith("?ci") ? { first: "ci" as const } : {})}
      />
    );
  if (at.startsWith("/runs/")) return <RunOne repo={part(at, 2)} id={Number(part(at, 3))} />;
  if (at === "/pulls") return <Pulls />;
  if (at === "/runs") return <Runs />;
  return <Dashboard />;
}

type How = NonNullable<Parameters<Ui["go"]>[1]>;
interface Shown {
  path: string;
  id: number;
  as: "" | "leave" | "layer push-in" | "push-out" | "pop-in" | "layer pop-out";
}

const staying = (p: Shown): boolean => p.as !== "push-out" && !p.as.includes("pop-out");

export interface Props {
  store: Store;
  backend: Backend;
  /** What stands before every path ("/demo"), or nothing. */
  base: string;
  now?: () => number;
  /** The demo's way to choose night or day. */
  look?: "night" | "day" | undefined;
  onUi?: (ui: Ui) => void;
  /** Stands over the page: the demo's Lock Screen, say. */
  over?: ComponentChildren;
}

export function App({
  store,
  backend,
  base,
  now = Date.now,
  look,
  onUi,
  over,
}: Props): JSX.Element {
  const phone = useMedia(narrow);
  const night = useMedia(dark);
  const here = (): string =>
    (location.pathname.slice(base.length) || "/") + (location.search === "?ci" ? "?ci" : "");
  const count = useRef(0);
  const [shown, show] = useState<Shown[]>(() => [{ path: here(), id: 0, as: "" }]);
  const [toasts, say] = useState<(Toast & { out?: boolean })[]>([]);
  const [first, open] = useState<Begin>();
  const [sheet, put] = useState<SheetOf>();
  const [merging, roars] = useState<Merging>();
  const [palette, find] = useState(false);
  const phoneNow = useRef(phone);
  phoneNow.current = phone;

  const last = useRef(here());

  // Which turn of the pages is the last: what one that was overtaken still had to do is not done.
  const turns = useRef(0);
  const turn = useCallback((path: string, how: How) => {
    last.current = path;
    if (how === "still") {
      // The same page with another part of it open.
      show((l) => l.map((p) => (staying(p) ? { ...p, path } : p)));
      return;
    }
    const id = ++turns.current;
    if (how === "none") {
      show([{ path, id, as: "" }]);
      return;
    }
    if (phoneNow.current && (how === "push" || how === "pop")) {
      show((l) => {
        // Of two pages in motion, the one that came is where the user is.
        const old = l.find(staying);
        const next: Shown = { path, id, as: how === "push" ? "layer push-in" : "pop-in" };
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
    show((l) => l.filter(staying).map((p) => ({ ...p, as: "leave" })));
    after(300, () => {
      if (turns.current === id) show([{ path: last.current, id, as: "" }]);
    });
  }, []);

  const ui = useMemo<Ui>(
    () => ({
      store,
      backend,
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
        const id = ++count.current;
        const ms = o.ms ?? (o.undo === undefined ? 2400 : 5000);
        say((l) => [
          ...l.slice(-1),
          {
            id,
            text,
            ms,
            ...(o.tick === undefined ? {} : { tick: o.tick }),
            ...(o.undo === undefined ? {} : { undo: o.undo }),
          },
        ]);
        after(ms, () => {
          say((l) => l.map((t) => (t.id === id ? { ...t, out: true } : t)));
        });
        after(ms + 300, () => {
          say((l) => l.filter((t) => t.id !== id));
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
      roar: (name, ok) =>
        new Promise((done) => {
          roars({ name, ok, done });
        }),
      find: () => {
        find(true);
      },
    }),
    [store, backend, phone, now, base],
  );

  useEffect(() => {
    onUi?.(ui);
  }, [ui]);
  const path = shown.find(staying)?.path ?? "/";
  useEffect(() => {
    backend.look(path.split("?")[0] ?? "/");
  }, [backend, path]);
  useEffect(() => {
    const move = (): void => {
      const to = here();
      const at = last.current;
      const how: How = depth(to) < depth(at) ? "pop" : depth(to) > depth(at) ? "push" : "swap";
      turn(to, how);
    };
    const key = (e: KeyboardEvent): void => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        find((v) => !v);
      }
    };
    addEventListener("popstate", move);
    addEventListener("keydown", key);
    return () => {
      removeEventListener("popstate", move);
      removeEventListener("keydown", key);
    };
  }, [base]);

  return (
    <UiContext.Provider value={ui}>
      <Frame phone={phone} night={night} look={look} path={path} shown={shown} />
      <div class={`app over ${phone ? "ph" : ""}`} data-night={nightOf(look, night)}>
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
        {over}
        <Toasts list={toasts} />
        {merging === undefined ? null : (
          <Roar
            of={merging}
            done={() => {
              roars(undefined);
            }}
          />
        )}
      </div>
    </UiContext.Provider>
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

const nightOf = (look: "night" | "day" | "system" | undefined, night: boolean): string =>
  look === "day" || (look !== "night" && !night) ? "0" : "1";

function Frame({
  phone,
  night,
  look,
  path,
  shown,
}: {
  phone: boolean;
  night: boolean;
  look: "night" | "day" | undefined;
  path: string;
  shown: Shown[];
}): JSX.Element {
  const chosen = usePart((s) => s.settings?.look);
  const line = usePart((s) => s.line);
  const seen = usePart((s) => s.seen);
  const asleep = usePart((s) => s.power.state === "asleep" || s.power.state === "stopped");
  const warned = usePart((s) => s.power.sleeps !== undefined);
  // Beside a doc there is half a page for each, and the sidebar makes room.
  const id = path.startsWith("/sessions/") ? path.split("/")[2] : undefined;
  const docs = usePart((s) => s.sessions?.find((x) => x.id === id)?.docs.length) ?? 0;
  const rail = !phone && docs > 0 && path.split("/").length === 3;
  const now = useNow();
  const off = line === "offline";
  const is = nightOf(look ?? chosen, night);
  useEffect(() => {
    document.documentElement.dataset.night = is;
    document
      .querySelector('meta[name="theme-color"]')
      ?.setAttribute("content", is === "1" ? "#0e1225" : "#eceef6");
  }, [is]);
  return (
    <div
      class={[
        "app",
        phone ? "ph" : "",
        phone && detail(path) ? "detail" : "",
        off ? "fadec off" : "",
        asleep ? "zz" : "",
        warned ? "warned" : "",
        rail ? "rail" : "",
      ].join(" ")}
      data-night={is}
    >
      {phone ? null : <Sidebar path={path} />}
      <main class="main">
        {off ? <Offline since={span(now - seen).replace(/ min$/, " minutes")} /> : null}
        <div class="views">
          {shown.map((p) => (
            <div class={`view ${p.as}`} key={p.id} inert={p.as === "leave" || p.as.endsWith("out")}>
              {page(p.path, phone)}
            </div>
          ))}
        </div>
      </main>
      {phone ? <Tabs path={path} /> : null}
      <Warning />
      <LinePill line={line} />
      <Power />
    </div>
  );
}

/** The full screens over the app: asleep, powering up, and a Rex that DevRex was not tested with. */
export function Power({ editor }: { editor?: () => void }): JSX.Element | null {
  const power = usePart((s) => s.power);
  const gate = usePart((s) => s.gate);
  const { backend, phone } = useUi();
  const [stay, keep] = useState(false);
  const was = useRef(power.state);
  const wake = (): void => {
    void backend.act({ do: "wake" });
  };
  // Ready stands for a moment, and then the app comes through it.
  useEffect(() => {
    const from = was.current;
    was.current = power.state;
    if (from !== "waking" || power.state !== "awake") return;
    keep(true);
    return after(1700 + 480, () => {
      keep(false);
    });
  }, [power.state]);
  const last = useRef(power.wake);
  if (power.wake !== undefined) last.current = power.wake;
  if (gate !== undefined) return <Gate at={gate} />;
  if (power.mismatch !== undefined) return <Mismatch {...power.mismatch} />;
  if (power.state === "waking" && power.wake !== undefined)
    return <PowerUp wake={power.wake} retry={wake} editor={editor !== undefined} />;
  if (power.state === "stopping" && power.down !== undefined)
    return <GoingDown down={power.down} wake={wake} />;
  if (stay && last.current !== undefined)
    return (
      <div class="opens">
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
