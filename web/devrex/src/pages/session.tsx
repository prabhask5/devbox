import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useNow, usePart, useUi } from "../context.ts";
import { after } from "../motion.ts";
import { useLive } from "../store.ts";
import { span } from "../text.ts";
import type { Chat as ChatData, Artifact, ArtifactInfo, Session as SessionData } from "../types.ts";
import { Empty } from "../ui/empty.tsx";
import { Avatar, Dot, ICON } from "../ui/icons.tsx";
import { Block, Choice, Head, Page, ShapeCard, ShapeHead } from "../ui/kit.tsx";
import { Card } from "./artifacts.tsx";
import { alone, Chat, RunHere, Strip } from "./chat.tsx";
import { Send, Turned, Versions, useTools } from "./artifact.tsx";
import { useDetails } from "./sheets.tsx";
import { Terminal } from "./terminal.tsx";

type View = "chat" | "term" | "artifact";

export function Session({ id }: { id: string }): JSX.Element {
  const { backend, phone, go } = useUi();
  const sessions = usePart((s) => s.sessions);
  const chat = usePart((s) => s.chats[id]);
  const s = sessions?.find((x) => x.id === id);
  const agent = s !== undefined && s.agent !== "tm";
  useEffect(() => backend.need("sessions", "artifacts"), []);
  useEffect(() => (agent ? backend.chat(id) : undefined), [id, agent]);
  if (sessions !== undefined && s === undefined) {
    return (
      <Page ready shape={null}>
        <Head
          title={phone ? "Session" : ""}
          {...(phone ? { back: { to: "/sessions", label: "Sessions" } } : {})}
        />
        <Empty
          scene="drawer"
          title="That session is closed"
          about="Look for it in History: for 7 days it can be picked up where it stopped."
        >
          <button
            type="button"
            class="btn"
            onClick={() => {
              go("/history");
            }}
          >
            Open History
          </button>
        </Empty>
      </Page>
    );
  }
  const ready = s !== undefined && (!agent || chat !== undefined);
  return (
    <Page ready={ready} of={["sessions"]} fixed shape={<Shape phone={phone} />}>
      {!ready ? null : s.agent === "tm" ? (
        <Plain s={s} />
      ) : chat === undefined ? null : (
        <Agent s={s} chat={chat} />
      )}
    </Page>
  );
}

function Plain({ s }: { s: SessionData }): JSX.Element {
  const { phone } = useUi();
  const [finding, find] = useState(false);
  const details = useDetails(s);
  return (
    <>
      {phone ? (
        <Head
          title={s.title}
          back={{ to: "/sessions", label: "Sessions" }}
          right={
            <span class="chips" style={{ flexWrap: "nowrap" }}>
              <span class="pill">
                <Dot state={s.state} />
                {s.note ?? "shell"}
              </span>
              <More open={details} />
            </span>
          }
        />
      ) : (
        <Title
          s={s}
          about={`${s.note ?? "A shell"} on ${s.place}`}
          right={
            <div class="chips">
              <button
                type="button"
                class="btn"
                onClick={() => {
                  find(!finding);
                }}
              >
                {ICON.search}Search scrollback
              </button>
              <More open={details} />
            </div>
          }
        />
      )}
      <div class="sess solo fillx it">
        <div class="vp t">
          <Terminal
            session={s.id}
            on
            find={finding}
            found={() => {
              find(false);
            }}
          />
        </div>
      </div>
    </>
  );
}

const More = ({ open }: { open: () => void }): JSX.Element => (
  <button type="button" class="ib" aria-label="Session details" onClick={open}>
    {ICON.more}
  </button>
);

function Title({
  s,
  about,
  right,
}: {
  s: SessionData;
  about?: string;
  right?: JSX.Element;
}): JSX.Element {
  const now = useNow();
  return (
    <header class="hd it">
      <div style={{ display: "flex", gap: "13px", alignItems: "center" }}>
        <Avatar kind={s.agent} />
        <div>
          <h1 class="h" style={{ fontSize: "24px" }}>
            {s.title}
          </h1>
          {about === undefined ? (
            <p class="hs st" style={{ marginTop: "2px" }}>
              <Dot state={s.state} />
              <span>{s.status}</span>
              <span style={{ color: "var(--fa)", fontWeight: 450 }}>
                {s.place}, {span(now - s.started)}
              </span>
            </p>
          ) : (
            <p class="hs" style={{ marginTop: "2px" }}>
              {about}
            </p>
          )}
        </div>
      </div>
      {right}
    </header>
  );
}

function Agent({ s, chat }: { s: SessionData; chat: ChatData }): JSX.Element {
  const { phone } = useUi();
  const details = useDetails(s);
  const all = usePart((st) => st.artifacts?.list);
  const artifacts = s.artifacts.flatMap((id) => all?.find((d) => d.id === id) ?? []);
  const has = s.artifacts.length > 0;
  const [view, see] = useState<View>("chat");
  // The switch is a set piece: the chat tilts away, the terminal wipes in behind a line of light.
  const [turn, set] = useState<"" | "tilt" | "back">("");
  const [slide, move] = useState<{ from: View; to: View }>();
  const flip = (to: View): void => {
    if (to === view) return;
    const from = view;
    see(to);
    if (phone && has) {
      // With an artifact there are three views side by side, and the finger moves them.
      move({ from, to });
      after(450, () => {
        move(undefined);
      });
      return;
    }
    set(to === "term" ? "tilt" : "back");
    after(to === "term" ? 700 : 560, () => {
      set("");
    });
  };
  useEffect(() => {
    const key = (e: KeyboardEvent): void => {
      if (e.key === "`" && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        flip(view === "chat" ? "term" : "chat");
      }
    };
    addEventListener("keydown", key);
    return () => {
      removeEventListener("keydown", key);
    };
  }, [view]);
  const swipe = useSwipe(phone && has, (by) => {
    const order: View[] = ["chat", "term", "artifact"];
    const to = order[order.indexOf(view) + by];
    if (to !== undefined) flip(to);
  });

  // An agent that touches an artifact lights it up; it stays lit until it is looked at.
  const [lit, light] = useState<string>();
  const last = s.artifact;
  const seen = useRef(last);
  const [chosen, choose] = useState<string | null | undefined>(
    s.artifacts.length === 1 ? s.artifacts[0] : undefined,
  );
  const open = chosen === undefined ? s.artifacts[0] : chosen;
  useEffect(() => {
    if (last === undefined || last === seen.current) return;
    seen.current = last;
    if (open === last && (view === "artifact" || !phone)) return;
    if (!has || s.artifacts.length === 1) choose(last);
    light(last);
  }, [last]);
  useEffect(() => {
    if (lit !== undefined && open === lit && (!phone || view === "artifact")) light(undefined);
  }, [open, view, lit]);
  useEffect(() => {
    if (!has && view === "artifact") see("chat");
  }, [has]);

  const pick = (
    <Choice<View>
      class="tog"
      options={[
        { value: "chat", label: "Chat" },
        { value: "term", label: "Terminal" },
        ...(phone && has ? [{ value: "artifact" as const, label: "Artifact" }] : []),
      ]}
      value={view}
      pick={flip}
      lit={lit === undefined ? undefined : "artifact"}
    />
  );
  const O: View[] = ["chat", "term", "artifact"];
  const back = slide !== undefined && O.indexOf(slide.to) < O.indexOf(slide.from) ? "rev" : "";
  const as = (v: View): string =>
    slide?.from === v ? `slA ${back}` : slide?.to === v ? `slB ${back}` : "";
  const shows = slide === undefined ? view : slide.from;
  const panel = (
    <DocSide s={s} chat={chat} artifacts={artifacts} open={open} choose={choose} lit={lit} />
  );
  const sess = useRef<HTMLDivElement>(null);
  return (
    <>
      {phone ? (
        <Head
          title={s.title}
          back={{ to: "/sessions", label: "Sessions" }}
          right={
            <span class="chips" style={{ flexWrap: "nowrap" }}>
              {pick}
              {has ? null : <More open={details} />}
            </span>
          }
        />
      ) : (
        <Title
          s={s}
          right={
            <div class="chips">
              {pick}
              <More open={details} />
            </div>
          }
        />
      )}
      <div class={`sess fillx it ${has && !phone ? "two" : ""}`} ref={sess}>
        <div
          class={`vp ${shows === "term" && turn !== "tilt" ? "t" : shows === "artifact" ? "dv" : ""} ${turn}`}
          {...swipe}
        >
          <i class="sline" />
          <div class={`side8 ${as("chat")}`}>
            <Chat s={s} chat={chat} />
          </div>
          <Terminal session={s.id} on={view === "term"} as={as("term")} />
          {phone && has ? <div class={`side8 d8 ${as("artifact")}`}>{panel}</div> : null}
        </div>
        {phone ? null : has ? (
          <>
            <Divider box={sess} />
            {panel}
          </>
        ) : (
          <Panel s={s} chat={chat} />
        )}
      </div>
    </>
  );
}

/** A finger that moves across, further than it moves up or down. */
function useSwipe(
  on: boolean,
  go: (by: 1 | -1) => void,
): { onTouchStart?: (e: TouchEvent) => void; onTouchEnd?: (e: TouchEvent) => void } {
  const from = useRef<{ x: number; y: number }>(undefined);
  if (!on) return {};
  return {
    onTouchStart: (e) => {
      const t = e.touches[0];
      from.current = t === undefined ? undefined : { x: t.clientX, y: t.clientY };
    },
    onTouchEnd: (e) => {
      const t = e.changedTouches[0];
      const a = from.current;
      if (t === undefined || a === undefined) return;
      const dx = t.clientX - a.x;
      if (Math.abs(dx) > 60 && Math.abs(dx) > 2 * Math.abs(t.clientY - a.y)) go(dx < 0 ? 1 : -1);
    },
  };
}

const WIDE = "devrex-panel";
/** Between the session and its artifact; it keeps the width it is given. */
function Divider({ box }: { box: { current: HTMLDivElement | null } }): JSX.Element {
  const [held, hold] = useState(false);
  const put = (w: number): void => {
    const e = box.current;
    if (e === null) return;
    const at = Math.min(e.offsetWidth * 0.68, Math.max(320, w));
    e.style.setProperty("--pw", `${String(Math.round(at))}px`);
    try {
      localStorage.setItem(WIDE, String(at / e.offsetWidth));
    } catch {
      // Without storage it is half the page again next time.
    }
  };
  useLayoutEffect(() => {
    let part = NaN;
    try {
      part = Number(localStorage.getItem(WIDE) ?? "x");
    } catch {
      // As above.
    }
    if (!Number.isNaN(part) && box.current !== null) put(part * box.current.offsetWidth);
  }, []);
  return (
    <i
      class={`dvd ${held ? "on" : ""}`}
      role="separator"
      tabIndex={0}
      aria-label="The width of the artifact"
      aria-orientation="vertical"
      onKeyDown={(e) => {
        const d = box.current?.querySelector<HTMLElement>(".dp");
        if (d == null) return;
        if (e.key === "ArrowLeft") put(d.offsetWidth + 24);
        if (e.key === "ArrowRight") put(d.offsetWidth - 24);
      }}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        hold(true);
        box.current?.classList.add("drag");
      }}
      onPointerMove={(e) => {
        if (held && box.current !== null)
          put(box.current.getBoundingClientRect().right - e.clientX);
      }}
      onPointerUp={() => {
        hold(false);
        box.current?.classList.remove("drag");
      }}
    />
  );
}

const TABS = ["Artifacts", "To-dos", "Files"] as const;

/** What the session has written: its artifacts, and beside them its to-dos and files. */
function DocSide({
  s,
  chat,
  artifacts,
  open,
  choose,
  lit,
}: {
  s: SessionData;
  chat: ChatData;
  artifacts: ArtifactInfo[];
  open: string | null | undefined;
  choose: (id: string | null) => void;
  lit: string | undefined;
}): JSX.Element {
  const { backend, phone } = useUi();
  const [tab, turn] = useState<(typeof TABS)[number]>("Artifacts");
  const { value: artifact } = useLive<Artifact>(
    backend,
    open == null ? undefined : `artifacts/${open}`,
  );
  const gone = (artifact?.deleted ?? 0) > 0;
  const { tools, raw, at, see } = useTools(gone ? undefined : artifact);
  const names = open == null ? [] : [open, ...s.artifacts.filter((d) => d !== open)];
  const nameOf = (id: string): string =>
    artifacts.find((d) => d.id === id)?.title ?? (artifact?.id === id ? artifact.title : "");
  const right =
    tab !== "Artifacts" && !phone ? null : artifact?.writing !== undefined ? (
      <span class="wr">
        <Avatar kind={artifact.writing} small />
        Writing
      </span>
    ) : (
      tools
    );
  return (
    <div class="dp">
      <div class="dph">
        {phone ? null : <Choice options={TABS} value={tab} pick={turn} />}
        {right}
      </div>
      {tab === "To-dos" ? (
        <div class="panel in8" style={{ paddingTop: "20px" }}>
          <Todos chat={chat} />
        </div>
      ) : tab === "Files" ? (
        <div class="panel in8" style={{ paddingTop: "20px" }}>
          <Files s={s} chat={chat} />
        </div>
      ) : (
        <>
          {s.artifacts.length < 2 ? null : (
            <div class="dsw">
              <button
                type="button"
                class="dall"
                aria-pressed={open === null}
                aria-label="All the artifacts in this session"
                onClick={() => {
                  choose(null);
                }}
              >
                {ICON.all}
                {s.artifacts.length}
              </button>
              {open === null ? (
                <span class="dchip" style={{ color: "var(--fa)" }}>
                  All the artifacts in this session
                </span>
              ) : (
                names.map((id) => (
                  <button
                    type="button"
                    key={id}
                    class={`dchip ${id === open ? "on" : ""} ${id === lit ? "lit fresh" : ""}`}
                    onClick={() => {
                      choose(id);
                    }}
                  >
                    {nameOf(id)}
                  </button>
                ))
              )}
            </div>
          )}
          {gone && artifact !== undefined ? (
            <div class="dgone in8">
              {ICON.bin}
              <b>This artifact was deleted</b>
              <p>You deleted it from Artifacts just now. It can come back for 30 days.</p>
              <button
                type="button"
                class="btn p"
                onClick={() => {
                  void backend.act({ do: "artifact-restore", artifact: artifact.id });
                }}
              >
                Put it back
              </button>
            </div>
          ) : open === null ? (
            <div class="dsc out8">
              <div class="dgrid">
                {artifacts.map((d) => (
                  <Card
                    key={d.id}
                    d={d}
                    lit={d.id === lit}
                    open={() => {
                      choose(d.id);
                    }}
                  />
                ))}
              </div>
            </div>
          ) : artifact === undefined ? (
            <div class="dsc" />
          ) : (
            <Turned
              key={artifact.id}
              artifact={artifact}
              raw={raw}
              {...(at === undefined ? {} : { at })}
            />
          )}
          {artifact === undefined || gone || open === null ? null : (
            <>
              <Send artifact={artifact} to={s.id} />
              {at === undefined ? null : (
                <Versions
                  artifact={artifact}
                  at={at}
                  see={see}
                  restored={() => {
                    see(undefined);
                  }}
                />
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}

const Todos = ({ chat }: { chat: ChatData }): JSX.Element => (
  <div class="todo">
    {chat.todos.map((t) => (
      <div key={t.text} class={t.state === "done" ? "ok" : t.state === "now" ? "on" : ""}>
        <i>{t.state === "done" ? ICON.tick : null}</i>
        {t.text}
      </div>
    ))}
    {chat.todos.length === 0 ? <p class="none">Its agent keeps no list for this.</p> : null}
  </div>
);

function Files({ s, chat }: { s: SessionData; chat: ChatData }): JSX.Element {
  const { go, phone } = useUi();
  return (
    <button
      type="button"
      class="files plain"
      aria-label="See the changes"
      onClick={() => {
        go(`/sessions/${s.id}/changes`, phone ? "push" : "swap");
      }}
    >
      {chat.files.map((f) => (
        <span class="p" key={f.path}>
          <span>{f.path.split("/").at(-1)}</span>
          <em>{f.fresh ? "new" : counts(f.added, f.removed)}</em>
        </span>
      ))}
    </button>
  );
}

export const counts = (added: number, removed: number): string =>
  [added > 0 ? `+${String(added)}` : "", removed > 0 ? `−${String(removed)}` : ""]
    .filter(Boolean)
    .join(" ");

/** Beside the chat: the to-dos, the files, the pictures and the machine. */
function Panel({ s, chat }: { s: SessionData; chat: ChatData }): JSX.Element {
  const { go } = useUi();
  const now = useNow();
  const done = chat.todos.filter((t) => t.state === "done").length;
  const m = chat.machine;
  return (
    <aside class="card panel">
      <h3>
        To-dos{" "}
        <span>
          {chat.todos.length === 0 ? "none" : `${String(done)} of ${String(chat.todos.length)}`}
        </span>
      </h3>
      <Todos chat={chat} />
      <hr />
      <h3>
        Files{" "}
        <span>{chat.files.length === 0 ? "none" : `${String(chat.files.length)} changed`}</span>
      </h3>
      <Files s={s} chat={chat} />
      {chat.shots === undefined ? null : (
        <>
          <hr />
          <h3>
            Screens <span>{chat.shots.count}</span>
          </h3>
          <Strip
            shots={chat.shots.first.slice(0, 3)}
            open={() => {
              go(`/sessions/${s.id}/screens`, "swap");
            }}
          />
        </>
      )}
      {m === undefined ? null : (
        <>
          <hr />
          <h3>Machine</h3>
          <div class="mc">
            <b>
              {ICON.cloud}GitHub, {m.system}
            </b>
            <span>
              {m.state === "starting"
                ? "starting"
                : `${m.state === "waits" ? "waiting" : "up"} ${span(now - m.since)}`}
            </span>
            {alone(chat) ? <RunHere s={s} /> : null}
          </div>
        </>
      )}
    </aside>
  );
}

const Shape = ({ phone }: { phone: boolean }): JSX.Element => (
  <>
    <ShapeHead />
    <div class="sess fillx">
      <ShapeCard i={0}>
        <div
          style={{
            position: "absolute",
            inset: "18px",
            display: "flex",
            flexDirection: "column",
            justifyContent: "flex-end",
            gap: "14px",
          }}
        >
          <Block w="62%" h={44} style={{ borderRadius: "16px", alignSelf: "flex-end" }} />
          <Block w="74%" />
          <Block w="58%" />
          <Block w="100%" h={114} style={{ borderRadius: "14px" }} />
          <Block w="66%" />
          <Block w="100%" h={86} style={{ borderRadius: "18px" }} />
        </div>
      </ShapeCard>
      {phone ? null : (
        <ShapeCard i={1}>
          <div style={{ display: "grid", gap: "16px" }}>
            <Block w={80} h={14} />
            {[80, 66, 74, 52].map((w) => (
              <Block key={w} w={`${String(w)}%`} />
            ))}
          </div>
        </ShapeCard>
      )}
    </div>
  </>
);
