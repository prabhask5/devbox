import type { ComponentChildren, JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { inUse } from "../backend.ts";
import { useNow, usePart, useUi } from "../context.ts";
import { after } from "../motion.ts";
import { clock, gib, span } from "../text.ts";
import type { LineState } from "../types.ts";
import { Eyes } from "./eyes.tsx";
import { Avatar, Dot, ICON, Mark } from "./icons.tsx";
import { Bar, Overlay, css } from "./kit.tsx";
import { say, unsay } from "./slip.tsx";

const NAV = [
  { path: "/", name: "Dashboard", short: "Home", icon: ICON.home },
  { path: "/sessions", name: "Sessions", icon: ICON.sessions },
  { path: "/artifacts", name: "Artifacts", icon: ICON.artifact },
  { path: "/history", name: "History", icon: ICON.history },
  { path: "/settings", name: "Settings", icon: ICON.settings },
];
/** The place in the navigation a page belongs to. */
function owner(path: string): string {
  if (path.startsWith("/sessions") || path === "/scheduled") return "/sessions";
  if (path.startsWith("/artifacts")) return "/artifacts";
  if (path === "/history") return "/history";
  if (path.startsWith("/settings")) return "/settings";
  // Nowhere: no place of the menu is open.
  return path === "/" || path.startsWith("/devbox") ? "/" : "";
}
/** Pages that the phone pushes over the list they come from, without the bar. */
export const detail = (path: string): boolean => /^\/(sessions|artifacts|settings)\/.+/.test(path);
/** How deep a page is under the bar's own: a deeper one is pushed, a shallower one uncovered. */
export const depth = (path: string): number => (detail(path) ? path.split("/").length - 2 : 0);

export function Sidebar({ path }: { path: string }): JSX.Element {
  const { go, find } = useUi();
  const sessions = usePart((s) => s.sessions?.length);
  const artifacts = usePart((s) => s.artifacts?.list.length);
  const load = usePart((s) => s.load);
  const power = usePart((s) => s.power.state);
  const at = NAV.findIndex((n) => n.path === owner(path));
  const count: Record<string, number | undefined> = {
    "/sessions": sessions,
    "/artifacts": artifacts,
  };
  return (
    <nav class="side" aria-label="DevRex">
      <div class="logo">
        <Mark />
        <span class="lb">DevRex</span>
      </div>
      <button type="button" class="kbar" onClick={find}>
        {ICON.search}
        <span class="lb">Search</span>
        <kbd>⌘K</kbd>
      </button>
      <div class="navs">
        {at < 0 ? null : (
          <span class="ind" style={{ transform: `translateY(${String(at * 42)}px)` }} />
        )}
        {NAV.map((n, i) => (
          <a
            key={n.path}
            class="nav"
            href={n.path}
            aria-current={i === at ? "page" : undefined}
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey) return;
              e.preventDefault();
              go(n.path);
            }}
          >
            {n.icon}
            <span class="lb">{n.name}</span>
            {count[n.path] === undefined ? null : <em>{count[n.path]}</em>}
          </a>
        ))}
      </div>
      <button
        type="button"
        class="boxc"
        onClick={() => {
          go("/devbox");
        }}
      >
        <b>
          <Dot state={power === "awake" ? "run" : "idle"} />
          <span class="lb">devbox</span>
          {load === undefined ? null : (
            <em>
              {gib(inUse(load))} / {gib(load.memory.total).replace(".0", "")} GiB
            </em>
          )}
        </b>
        <Bar part={load === undefined ? 0 : inUse(load) / load.memory.total} />
      </button>
    </nav>
  );
}

/** The bar at the bottom of a phone. What marks the page that is open is DevRex's own visor: it
 * stretches over to the next one with its eyes on where it goes, blinks, and is that page's icon. */
export function Tabs({ path }: { path: string }): JSX.Element {
  const { go, begin, backend } = useUi();
  const asleep = usePart((s) => s.power.state === "asleep" || s.power.state === "stopped");
  const needs = usePart((s) => s.sessions?.filter((x) => x.ask !== undefined).length ?? 0);
  const runs = usePart((s) => s.sessions?.some((x) => x.state === "run") === true);
  const at = NAV.findIndex((n) => n.path === owner(path));
  const was = useRef(at);
  const [way, moves] = useState<"" | "l" | "r">("");
  useLayoutEffect(() => {
    if (was.current === at) return;
    moves(at > was.current ? "r" : "l");
    was.current = at;
    return after(520, () => {
      moves("");
    });
  }, [at]);
  return (
    <>
      <div class="fade" />
      <nav
        class={`tabs ${way === "" ? "" : `shifts ${way}`}`}
        style={css({ "--n": NAV.length, "--at": Math.max(0, at) })}
        aria-label="DevRex"
      >
        <span class="visor" style={at < 0 ? { opacity: 0 } : {}}>
          <Eyes mood={way === "" ? "calm" : "wide"} />
        </span>
        {NAV.map((n, i) => (
          <button
            key={n.path}
            type="button"
            class="tab"
            data-p={n.path}
            aria-current={i === at ? "page" : undefined}
            onClick={() => {
              go(n.path);
            }}
          >
            <span class="ti">
              {n.icon}
              {n.path === "/" && needs > 0 ? <em key={needs}>{needs}</em> : null}
            </span>
            {n.short ?? n.name}
          </button>
        ))}
      </nav>
      <button
        type="button"
        class={`fab ${asleep ? "wakes" : ""} ${runs ? "runs" : ""}`}
        aria-label={asleep ? "Power up" : "New session"}
        onClick={() => {
          if (asleep) void backend.act({ do: "wake" }).catch(() => undefined);
          else begin();
        }}
      >
        <svg class="ringf" viewBox="0 0 64 64" aria-hidden="true">
          <circle cx="32" cy="32" r="28.5" pathLength={60} />
        </svg>
        {asleep ? ICON.power : ICON.plus}
      </button>
    </>
  );
}

interface Hit {
  key: string;
  icon: JSX.Element;
  name: string;
  what: string;
  do: () => void;
}

const SECTIONS = [
  "Notifications",
  "Agents",
  "Connections",
  "Repositories",
  "Devices",
  "Terminal keys",
];
const SLUG: Record<string, string> = { "Terminal keys": "keys" };

export function Palette({ open, close }: { open: boolean; close: () => void }): JSX.Element | null {
  const { go, begin, backend } = useUi();
  // What needs the user comes first.
  const sessions = (usePart((s) => s.sessions) ?? []).toSorted(
    (a, b) => Number(b.state === "need") - Number(a.state === "need"),
  );
  const artifacts = usePart((s) => s.artifacts?.list) ?? [];
  const [q, type] = useState("");
  const [at, point] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    if (open) {
      type("");
      point(0);
      input.current?.focus({ preventScroll: true });
    }
  }, [open]);
  const icon = (i: JSX.Element): JSX.Element => <span class="av s i">{i}</span>;
  const all: Hit[] = [
    ...sessions.map((s) => ({
      key: s.id,
      icon: <Avatar kind={s.agent} small />,
      name: s.title,
      what: "Session",
      do: () => {
        go(`/sessions/${s.id}`);
      },
    })),
    ...artifacts.map((d) => ({
      key: d.id,
      icon: icon(ICON.artifact),
      name: d.title,
      what: "Artifact",
      do: () => {
        go(`/artifacts/${d.id}`);
      },
    })),
    {
      key: "new",
      icon: icon(ICON.plus),
      name: "New agent session",
      what: "Start",
      do: () => {
        begin();
      },
    },
    {
      key: "new-term",
      icon: <Avatar kind="tm" small />,
      name: "New terminal",
      what: "Start",
      do: () => {
        begin({ terminal: true });
      },
    },
    {
      key: "new-artifact",
      icon: icon(ICON.artifact),
      name: "New artifact",
      what: "Start",
      do: () => {
        void backend.act({ do: "artifact-new" }).then(({ id }) => {
          if (id !== undefined) go(`/artifacts/${id}`);
        });
      },
    },
    ...NAV.map((n) => ({
      key: n.path,
      icon: icon(n.icon),
      name: n.name,
      what: "Page",
      do: () => {
        go(n.path);
      },
    })),
    {
      key: "/devbox",
      icon: icon(ICON.power),
      name: "devbox",
      what: "Page",
      do: () => {
        go("/devbox");
      },
    },
    ...SECTIONS.map((n) => ({
      key: `set-${n}`,
      icon: icon(ICON.settings),
      name: n,
      what: "Setting",
      do: () => {
        go(`/settings/${SLUG[n] ?? n.toLowerCase()}`);
      },
    })),
  ];
  const words = q.toLowerCase().trim();
  // Before anything is typed: what is open, the last artifact, and what can be started.
  const first = [
    ...all.filter((h) => h.what === "Session").slice(0, 3),
    ...all.filter((h) => h.what === "Artifact").slice(0, 1),
    ...all.filter((h) => h.what === "Start").slice(0, 2),
  ];
  const hits =
    words === "" ? first : all.filter((h) => h.name.toLowerCase().includes(words)).slice(0, 6);
  const take = (h: Hit | undefined): void => {
    if (h === undefined) return;
    close();
    h.do();
  };
  return (
    <Overlay open={open} close={close} class="pal" label="Search or jump to">
      <input
        ref={input}
        value={q}
        placeholder="Search or jump to"
        aria-label="Search or jump to"
        onInput={(e) => {
          type(e.currentTarget.value);
          point(0);
        }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") {
            e.preventDefault();
            point((n) => Math.min(hits.length - 1, n + 1));
          }
          if (e.key === "ArrowUp") {
            e.preventDefault();
            point((n) => Math.max(0, n - 1));
          }
          if (e.key === "Enter") take(hits[at]);
        }}
      />
      <div class="hits">
        {hits.map((h, i) => (
          <button
            type="button"
            class={`hit in ${i === at ? "sel" : ""}`}
            key={h.key + words}
            style={css({ "--i": i })}
            onPointerMove={() => {
              point(i);
            }}
            onClick={() => {
              take(h);
            }}
          >
            {h.icon}
            <span class="cut8">{h.name}</span>
            <em>{h.what}</em>
          </button>
        ))}
        {hits.length === 0 ? <p class="none">Nothing matches.</p> : null}
      </div>
    </Overlay>
  );
}

/** How old what is shown is, while there is no signal or the server does not answer. */
export function Away({ line, seen }: { line: LineState; seen: number }): JSX.Element | null {
  const { backend } = useUi();
  const now = useNow();
  const before = useRef<LineState>("live");
  const age = span(now - seen).replace(/ min$/, now - seen < 120_000 ? " minute" : " minutes");
  useEffect(() => {
    const was = before.current;
    before.current = line;
    if (line === was) return;
    if (line === "offline") {
      unsay("server");
      say({
        text: "No signal.",
        about: `You see it as it was ${age} ago.`,
        ms: 4000,
        mood: "sleep",
        key: "signal",
      });
      return;
    }
    if (line === "trying") {
      say({
        text: "Your server isn’t answering.",
        about: "Nothing is lost. It keeps trying.",
        mood: "work",
        key: "server",
        button: {
          label: "Try now",
          do: () => {
            backend.again();
          },
        },
      });
      return;
    }
    unsay("server");
    if (line === "live" && (was === "offline" || was === "trying"))
      say({
        text: "Back online.",
        about: "Everything is new again.",
        ms: 4000,
        mood: "good",
        key: "signal",
      });
  }, [line]);
  if (line === "live" || line === "reading") return null;
  return (
    <div class="aged" role="status">
      <Eyes mood={line === "offline" ? "sleep" : "work"} />
      {line === "offline" ? "No signal" : "No answer"}, as of {clock(seen)}
    </div>
  );
}

/** On the phone, what is under it stands as it last was while devbox sleeps, without its colour. */
export function WhileAsleep({ children }: { children: ComponentChildren }): JSX.Element {
  const { phone, backend } = useUi();
  const power = usePart((s) => s.power);
  const now = useNow();
  const asleep = power.state === "asleep" || power.state === "stopped";
  if (!phone) return <>{children}</>;
  return (
    <>
      {asleep ? (
        <div class="slpb it" role="status">
          {ICON.moon}
          <span>
            <b>devbox is asleep</b>
            <small>As it stood {span(now - power.since)} ago</small>
          </span>
          <button
            type="button"
            class="btn p"
            onClick={() => {
              void backend.act({ do: "wake" });
            }}
          >
            Power up
          </button>
        </div>
      ) : null}
      <div class={asleep ? "lastk" : "lastk wake"} inert={asleep}>
        {children}
      </div>
    </>
  );
}

/** devbox sleeps in a minute: it is said on every page, and any key, click or tap calls it off. */
export function Warning(): JSX.Element | null {
  const { backend, phone, toast, now } = useUi();
  const until = usePart((s) => s.power.sleeps);
  const [left, count] = useState(60);
  const called = useRef(false);
  useEffect(() => {
    if (until === undefined) return;
    called.current = false;
    const look = (): void => {
      count(Math.max(0, Math.ceil((until - now()) / 1000)));
    };
    look();
    const id = setInterval(look, 250);
    const stay = (): void => {
      if (called.current) return;
      called.current = true;
      backend.act({ do: "stay" }).then(
        () => {
          toast("Awake for 5 more minutes");
        },
        () => {
          called.current = false;
        },
      );
    };
    addEventListener("pointerdown", stay, true);
    addEventListener("keydown", stay, true);
    return () => {
      clearInterval(id);
      removeEventListener("pointerdown", stay, true);
      removeEventListener("keydown", stay, true);
    };
  }, [until]);
  if (until === undefined) return null;
  return (
    <div class="zwarn" role="alert">
      <div class="cd">
        <svg viewBox="0 0 34 34" aria-hidden="true">
          <circle cx="17" cy="17" r="15" stroke="rgba(20,24,46,.16)" />
          <circle
            cx="17"
            cy="17"
            r="15"
            stroke="#14182e"
            pathLength={60}
            stroke-dasharray={`${String(Math.min(60, left))} 60`}
          />
        </svg>
        <span>{left}</span>
      </div>
      <div>
        <b>devbox goes to sleep</b>
        <small>
          {phone
            ? "Nothing is running. Tap anywhere to keep it."
            : "Nothing is running. Any key, click or tap keeps it awake."}
        </small>
      </div>
      <button type="button" class="btn">
        Keep it awake
      </button>
    </div>
  );
}
