import type { ComponentChildren, JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { inUse } from "../backend.ts";
import { useNow, usePart, useUi } from "../context.ts";
import type { Toast } from "../context.ts";
import { after } from "../motion.ts";
import { gib, span } from "../text.ts";
import type { LineState } from "../types.ts";
import { Avatar, Dot, ICON, Mark, Tick } from "./icons.tsx";
import { Bar, Overlay, css } from "./kit.tsx";

const NAV = [
  { path: "/", name: "Dashboard", icon: ICON.home },
  { path: "/sessions", name: "Sessions", icon: ICON.sessions },
  { path: "/artifacts", name: "Artifacts", icon: ICON.doc },
  { path: "/history", name: "History", icon: ICON.history },
  { path: "/settings", name: "Settings", icon: ICON.settings },
];
const TABS = [
  { path: "/", name: "Home", icon: ICON.home },
  { path: "/sessions", name: "Sessions", icon: ICON.sessions },
  { path: "/pulls", name: "PRs", icon: ICON.pull },
  { path: "/runs", name: "Runs", icon: ICON.runs },
  { path: "/artifacts", name: "Artifacts", icon: ICON.doc },
];
/** The place in the navigation a page belongs to. */
function owner(path: string, phone: boolean): string {
  if (path.startsWith("/sessions") || path === "/scheduled") return "/sessions";
  if (path.startsWith("/artifacts")) return "/artifacts";
  if (path.startsWith("/pulls")) return "/pulls";
  if (path.startsWith("/runs")) return "/runs";
  if (path === "/history") return phone ? "/sessions" : "/history";
  if (path.startsWith("/settings")) return phone ? "/" : "/settings";
  return "/";
}
/** Pages that the phone pushes over the list they come from, without the bar. */
export const detail = (path: string): boolean =>
  /^\/(sessions|artifacts|pulls|runs)\/.+|^\/settings/.test(path);
/** How deep a page is under the bar's own: a deeper one is pushed, a shallower one uncovered. */
export const depth = (path: string): number =>
  detail(path)
    ? path.split("/").length -
      (/^\/(pulls|runs)\//.test(path) ? 3 : path.startsWith("/sessions/") ? 2 : 1)
    : 0;

export function Sidebar({ path }: { path: string }): JSX.Element {
  const { go, find } = useUi();
  const sessions = usePart((s) => s.sessions?.length);
  const docs = usePart((s) => s.docs?.list.length);
  const load = usePart((s) => s.load);
  const power = usePart((s) => s.power.state);
  const at = NAV.findIndex((n) => n.path === owner(path, false));
  const count: Record<string, number | undefined> = { "/sessions": sessions, "/artifacts": docs };
  return (
    <nav class="side" aria-label="DevRex">
      <div class="logo">
        <span class="mark">
          <Mark />
        </span>
        <span class="lb">DevRex</span>
      </div>
      <button type="button" class="kbar" onClick={find}>
        {ICON.search}
        <span class="lb">Search</span>
        <kbd>⌘K</kbd>
      </button>
      <div class="navs">
        <span class="ind" style={{ transform: `translateY(${String(at * 42)}px)` }} />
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

export function Tabs({ path }: { path: string }): JSX.Element {
  const { go, begin, backend } = useUi();
  const asleep = usePart((s) => s.power.state === "asleep" || s.power.state === "stopped");
  const at = owner(path, true);
  return (
    <>
      <div class="fade" />
      <nav class="tabs" style={css({ "--n": TABS.length })} aria-label="DevRex">
        {TABS.map((n) => (
          <button
            key={n.path}
            type="button"
            class="tab"
            data-p={n.path}
            aria-current={n.path === at ? "page" : undefined}
            onClick={() => {
              go(n.path);
            }}
          >
            {n.icon}
            {n.name}
          </button>
        ))}
      </nav>
      {asleep ? (
        <button
          type="button"
          class="fab"
          aria-label="Power up"
          onClick={() => {
            void backend.act({ do: "wake" });
          }}
        >
          {ICON.power}
        </button>
      ) : (
        <button
          type="button"
          class="fab"
          aria-label="New session"
          onClick={() => {
            begin();
          }}
        >
          {ICON.plus}
        </button>
      )}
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
  "Your Mac",
  "Machines",
  "Repositories",
  "Devices",
  "Terminal keys",
];
const SLUG: Record<string, string> = { "Your Mac": "mac", "Terminal keys": "keys" };

export function Palette({ open, close }: { open: boolean; close: () => void }): JSX.Element | null {
  const { go, begin, backend } = useUi();
  // What needs the user comes first.
  const sessions = (usePart((s) => s.sessions) ?? []).toSorted(
    (a, b) => Number(b.state === "need") - Number(a.state === "need"),
  );
  const docs = usePart((s) => s.docs?.list) ?? [];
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
    ...docs.map((d) => ({
      key: d.id,
      icon: icon(ICON.doc),
      name: d.title,
      what: "Doc",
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
      key: "new-doc",
      icon: icon(ICON.doc),
      name: "New doc",
      what: "Start",
      do: () => {
        void backend.act({ do: "doc-new" }).then(({ id }) => {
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
  // Before anything is typed: what is open, the last doc, and what can be started.
  const first = [
    ...all.filter((h) => h.what === "Session").slice(0, 3),
    ...all.filter((h) => h.what === "Doc").slice(0, 1),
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
            {h.name}
            <em>{h.what}</em>
          </button>
        ))}
        {hits.length === 0 ? <p class="none">Nothing matches.</p> : null}
      </div>
    </Overlay>
  );
}

export const Toasts = ({ list }: { list: (Toast & { out?: boolean })[] }): JSX.Element => (
  <div aria-live="polite">
    {list.map((t) => (
      <div key={t.id} class={`toast ${t.out === true ? "out" : ""}`}>
        {t.tick === true ? <Tick /> : null}
        {t.text}
        {t.undo === undefined ? null : (
          <>
            <button type="button" onClick={t.undo}>
              Undo
            </button>
            <i class="dline" />
          </>
        )}
      </div>
    ))}
  </div>
);

/** Says that the line to devbox is down, but only once it has been for two seconds. */
export function LinePill({ line }: { line: LineState }): JSX.Element | null {
  const [show, set] = useState<LineState | "back">();
  const [out, leave] = useState(false);
  useEffect(() => {
    if (line === "trying" || line === "reading") {
      set(line);
      leave(false);
      return;
    }
    if (show === undefined) return;
    set("back");
    const a = after(900, () => {
      leave(true);
    });
    const b = after(1200, () => {
      set(undefined);
      leave(false);
    });
    return () => {
      a();
      b();
    };
  }, [line]);
  if (show === undefined) return null;
  return (
    <div class={`lpl ${out ? "out" : ""}`} role="status">
      {show === "back" ? (
        <>
          <Tick />
          Live
        </>
      ) : (
        <>
          <span class="spin" />
          {show === "reading" ? "Reading everything again" : "Connecting again"}
        </>
      )}
    </div>
  );
}

export function Offline({ since }: { since: string }): JSX.Element {
  return (
    <div class="banner drop" role="status">
      {ICON.offline}
      <span>You're offline. This is how things stood {since} ago.</span>
    </div>
  );
}

/** On the phone, what is under it stands as it last was while devbox sleeps, without its colour. */
export function WhileAsleep({
  children,
  live = null,
}: {
  children: ComponentChildren;
  /** What is true all the same, above what is not. */
  live?: ComponentChildren;
}): JSX.Element {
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
      {asleep ? live : null}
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
          toast("Awake for 5 more minutes", { tick: true, ms: 1700 });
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
