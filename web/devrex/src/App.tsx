import type { JSX } from "preact";
import { useCallback, useEffect, useMemo, useRef, useState } from "preact/hooks";
import type { Backend } from "./backend.ts";
import { UiContext, useNow, usePart, useUi } from "./context.ts";
import type { Toast, Ui } from "./context.ts";
import { after } from "./motion.ts";
import { Artifacts } from "./pages/artifacts.tsx";
import { Dashboard } from "./pages/dashboard.tsx";
import { Devbox } from "./pages/devbox.tsx";
import { History } from "./pages/history.tsx";
import { Session } from "./pages/session.tsx";
import { Sessions } from "./pages/sessions.tsx";
import { Settings } from "./pages/settings.tsx";
import { Mismatch, PowerUp, Standby } from "./pages/stages.tsx";
import type { Store } from "./store.ts";
import { span } from "./text.ts";
import {
  LinePill,
  NewSession,
  Offline,
  Palette,
  Sidebar,
  Tabs,
  Toasts,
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

function page(path: string, phone: boolean): JSX.Element {
  if (path.startsWith("/sessions/")) return <Session id={decodeURIComponent(path.slice(10))} />;
  if (path === "/sessions") return <Sessions />;
  if (path === "/history") return phone ? <Sessions first="History" /> : <History />;
  if (path === "/settings") return <Settings />;
  if (path === "/devbox") return <Devbox />;
  if (path.startsWith("/artifacts")) return <Artifacts />;
  return <Dashboard />;
}

type How = "swap" | "push" | "pop" | "none";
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
}

export function App({ store, backend, base, now = Date.now, look, onUi }: Props): JSX.Element {
  const phone = useMedia(narrow);
  const night = useMedia(dark);
  const here = (): string => location.pathname.slice(base.length) || "/";
  const count = useRef(0);
  const [shown, show] = useState<Shown[]>(() => [{ path: here(), id: 0, as: "" }]);
  const [toasts, say] = useState<(Toast & { out?: boolean })[]>([]);
  const [sheet, open] = useState<{ text: string }>();
  const [palette, find] = useState(false);
  const phoneNow = useRef(phone);
  phoneNow.current = phone;

  const last = useRef(here());

  const turn = useCallback((path: string, how: How) => {
    last.current = path;
    const id = ++count.current;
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
        show((l) => l.filter((p) => p.id === id).map((p) => ({ ...p, as: "" })));
      });
      return;
    }
    show((l) => l.filter(staying).map((p) => ({ ...p, as: "leave" })));
    after(300, () => {
      if (count.current === id) show([{ path, id, as: "" }]);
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
        open({ text: o?.text ?? "" });
      },
      find: () => {
        find(true);
      },
    }),
    [store, backend, phone, now, base],
  );

  useEffect(() => {
    onUi?.(ui);
  }, [ui]);
  useEffect(() => {
    const move = (): void => {
      const to = here();
      const at = last.current;
      const how: How =
        detail(at) && !detail(to) ? "pop" : !detail(at) && detail(to) ? "push" : "swap";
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
      <Frame
        phone={phone}
        night={night}
        look={look}
        path={shown.find(staying)?.path ?? "/"}
        shown={shown}
      />
      <div class={`app over ${phone ? "ph" : ""}`} data-night={nightOf(look, night)}>
        <NewSession
          open={sheet !== undefined}
          close={() => {
            open(undefined);
          }}
          first={sheet?.text ?? ""}
        />
        {phone ? null : (
          <Palette
            open={palette}
            close={() => {
              find(false);
            }}
          />
        )}
        <Toasts list={toasts} />
      </div>
    </UiContext.Provider>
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
      class={`app ${phone ? "ph" : ""} ${phone && detail(path) ? "detail" : ""} ${off ? "fadec off" : ""}`}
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
      <LinePill line={line} />
      <Power />
    </div>
  );
}

/** The full screens over the app: asleep, powering up, and a Rex that DevRex was not tested with. */
function Power(): JSX.Element | null {
  const power = usePart((s) => s.power);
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
  if (power.mismatch !== undefined) return <Mismatch {...power.mismatch} />;
  if (power.state === "waking" && power.wake !== undefined)
    return <PowerUp wake={power.wake} retry={wake} />;
  if (stay && last.current !== undefined)
    return (
      <div class="opens">
        <PowerUp wake={{ ...last.current, phase: 5, part: 0 }} retry={wake} />
      </div>
    );
  if (!phone && (power.state === "asleep" || power.state === "stopped"))
    return <Standby power={power} wake={wake} />;
  return null;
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
