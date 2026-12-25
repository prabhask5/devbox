import type { ComponentChildren, JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { inUse } from "../backend.ts";
import { useNow, usePart, useUi } from "../context.ts";
import type { Toast } from "../context.ts";
import { after } from "../motion.ts";
import { AGENT, few, gib, span } from "../text.ts";
import type { AgentKind, LineState } from "../types.ts";
import { Avatar, Dot, ICON, Mark, Tick } from "./icons.tsx";
import { Bar, Overlay, css } from "./kit.tsx";

const NAV = [
  { path: "/", name: "Dashboard", phone: "Home", icon: ICON.home },
  { path: "/sessions", name: "Sessions", phone: "Sessions", icon: ICON.sessions },
  { path: "/artifacts", name: "Artifacts", phone: "Artifacts", icon: ICON.doc },
  { path: "/history", name: "History", icon: ICON.history },
  { path: "/settings", name: "Settings", icon: ICON.settings },
];
/** The place in the navigation a page belongs to. */
function owner(path: string, phone: boolean): string {
  if (path.startsWith("/sessions")) return "/sessions";
  if (path.startsWith("/artifacts")) return "/artifacts";
  if (path === "/history") return phone ? "/sessions" : "/history";
  if (path === "/settings") return phone ? "/" : "/settings";
  return "/";
}
/** Pages that the phone pushes over the list they come from, without the bar. */
export const detail = (path: string): boolean =>
  /^\/(sessions|artifacts)\/.+|^\/settings$|^\/devbox$/.test(path);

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
  const tabs = NAV.filter((n) => n.phone !== undefined);
  return (
    <>
      <div class="fade" />
      <nav class="tabs" style={css({ "--n": tabs.length })} aria-label="DevRex">
        {tabs.map((n) => (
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
            {n.phone}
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

const KINDS: AgentKind[] = ["cc", "cx", "oc", "tm"];

export function NewSession({
  open,
  close,
  first,
}: {
  open: boolean;
  close: () => void;
  first: string;
}): JSX.Element | null {
  const { backend, go, toast, phone } = useUi();
  const load = usePart((s) => s.load);
  const repos = usePart((s) => s.settings?.repos);
  const [kind, pick] = useState<AgentKind>("cc");
  const [text, type] = useState(first);
  const [repo, choose] = useState("");
  const area = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (!open) return;
    type(first);
    backend.need("settings");
    backend.need("load");
    area.current?.focus({ preventScroll: true });
  }, [open, first]);
  const room = load?.room;
  const free = load === undefined ? "" : `${gib(load.memory.total - inUse(load))} GiB free, `;
  const fit =
    room === undefined
      ? ""
      : room <= 0
        ? `${free}too little for one more`
        : `${free}enough for ${few(room)}`;
  const start = (): void => {
    close();
    backend
      .act({
        do: "start",
        agent: kind,
        repo: repo === "" ? (repos?.[0]?.name ?? "") : repo,
        text: text.trim(),
      })
      .then(
        () => {
          go("/sessions");
        },
        (e: unknown) => {
          toast(e instanceof Error ? e.message : "The session did not start");
        },
      );
  };
  return (
    <Overlay open={open} close={close} class="nw" label="New session">
      {phone ? <div class="grab" /> : null}
      <h3>New session</h3>
      <div class="kinds" role="radiogroup" aria-label="Agent">
        {KINDS.map((k) => (
          <button
            key={k}
            type="button"
            role="radio"
            aria-checked={k === kind}
            class={k === kind ? "on" : ""}
            onClick={() => {
              pick(k);
            }}
          >
            <Avatar kind={k} />
            {AGENT[k]}
          </button>
        ))}
      </div>
      {kind === "tm" ? null : (
        <textarea
          ref={area}
          class="prompt"
          value={text}
          aria-label="What should it do?"
          placeholder="What should it do?"
          onInput={(e) => {
            type(e.currentTarget.value);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) start();
          }}
        />
      )}
      <div class="chips" style={kind === "tm" ? { marginTop: "12px" } : {}}>
        <label class="chip pickc">
          {repo === "" ? (repos?.[0]?.name ?? "repository") : repo}
          <select
            aria-label="Repository"
            value={repo}
            onChange={(e) => {
              choose(e.currentTarget.value);
            }}
          >
            {(repos ?? []).map((r) => (
              <option key={r.name} value={r.name}>
                {r.name}
              </option>
            ))}
          </select>
        </label>
      </div>
      <div class="shf">
        <span class="fit">{fit}</span>
        <button type="button" class="btn p" onClick={start}>
          {room !== undefined && room <= 0 ? "Start anyway" : "Start"}
        </button>
      </div>
    </Overlay>
  );
}

interface Hit {
  key: string;
  icon: JSX.Element;
  name: string;
  what: string;
  do: () => void;
}

export function Palette({ open, close }: { open: boolean; close: () => void }): JSX.Element | null {
  const { go, begin } = useUi();
  const sessions = usePart((s) => s.sessions) ?? [];
  const docs = usePart((s) => s.docs?.list) ?? [];
  const [q, type] = useState("");
  const [at, point] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (open) {
      type("");
      point(0);
      input.current?.focus();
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
      name: "New session",
      what: "Start",
      do: () => {
        begin();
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
  ];
  const words = q.toLowerCase().trim();
  const hits = all.filter((h) => words === "" || h.name.toLowerCase().includes(words)).slice(0, 6);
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
