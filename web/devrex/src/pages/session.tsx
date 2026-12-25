import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useNow, usePart, useUi } from "../context.ts";
import { after } from "../motion.ts";
import { AGENT, span } from "../text.ts";
import type { Chat as ChatData, ChatItem, Session as SessionData, Tool } from "../types.ts";
import { Avatar, Dot, ICON, Tick } from "../ui/icons.tsx";
import { Block, Choice, Head, Page, ShapeCard, ShapeHead } from "../ui/kit.tsx";
import { Terminal } from "./terminal.tsx";

type View = "chat" | "term";
const VIEWS = [
  { value: "chat", label: "Chat" },
  { value: "term", label: "Terminal" },
] as const;

export function Session({ id }: { id: string }): JSX.Element {
  const { backend, phone, go } = useUi();
  const sessions = usePart((s) => s.sessions);
  const chat = usePart((s) => s.chats[id]);
  const s = sessions?.find((x) => x.id === id);
  const agent = s !== undefined && s.agent !== "tm";
  useEffect(() => {
    backend.need("sessions");
  }, []);
  useEffect(() => (agent ? backend.chat(id) : undefined), [id, agent]);
  if (sessions !== undefined && s === undefined) {
    return (
      <Page ready shape={null}>
        <Head
          title="Session"
          {...(phone ? { back: { to: "/sessions", label: "Sessions" } } : {})}
        />
        <div class="emp it">
          <h2>That session is over</h2>
          <p>Look for it in History: it can be picked up where it stopped.</p>
          <button
            type="button"
            class="btn"
            onClick={() => {
              go("/history");
            }}
          >
            Open History
          </button>
        </div>
      </Page>
    );
  }
  const ready = s !== undefined && (!agent || chat !== undefined);
  return (
    <Page ready={ready} fixed shape={<Shape phone={phone} />}>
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
  return (
    <>
      {phone ? (
        <Head
          title={s.title}
          back={{ to: "/sessions", label: "Sessions" }}
          right={
            <span class="pill">
              <Dot state="run" />
              {s.note ?? "shell"}
            </span>
          }
        />
      ) : (
        <Title s={s} about={`${s.note ?? "A shell"} on ${s.place}`} />
      )}
      <div class="sess solo fillx it">
        <div class="vp t">
          <Terminal session={s.id} on search />
        </div>
      </div>
    </>
  );
}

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
  const [view, see] = useState<View>("chat");
  // The switch is a set piece: the chat tilts away, the terminal wipes in behind a line of light.
  const [turn, set] = useState<"" | "tilt" | "back">("");
  const flip = (to: View): void => {
    if (to === view) return;
    see(to);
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
  const pick = <Choice<View> class="tog" options={VIEWS} value={view} pick={flip} />;
  return (
    <>
      {phone ? (
        <Head title={s.title} back={{ to: "/sessions", label: "Sessions" }} right={pick} />
      ) : (
        <Title s={s} right={pick} />
      )}
      <div class="sess fillx it">
        <div class={`vp ${view === "term" && turn !== "tilt" ? "t" : ""} ${turn}`}>
          <i class="sline" />
          <Chat s={s} chat={chat} />
          <Terminal session={s.id} on={view === "term"} />
        </div>
        {phone ? null : <Panel chat={chat} />}
      </div>
    </>
  );
}

function Panel({ chat }: { chat: ChatData }): JSX.Element {
  const done = chat.todos.filter((t) => t.state === "done").length;
  return (
    <aside class="card panel">
      <h3>
        To-dos{" "}
        <span>
          {chat.todos.length === 0 ? "none" : `${String(done)} of ${String(chat.todos.length)}`}
        </span>
      </h3>
      <div class="todo">
        {chat.todos.map((t) => (
          <div key={t.text} class={t.state === "done" ? "ok" : t.state === "now" ? "on" : ""}>
            <i>{t.state === "done" ? ICON.tick : null}</i>
            {t.text}
          </div>
        ))}
      </div>
      <hr />
      <h3>
        Files <span>{chat.files.length} changed</span>
      </h3>
      <div class="files">
        {chat.files.map((f) => (
          <p key={f.path}>
            <span>{f.path.split("/").at(-1)}</span>
            <em>
              {f.fresh
                ? "new"
                : [
                    f.added > 0 ? `+${String(f.added)}` : "",
                    f.removed > 0 ? `−${String(f.removed)}` : "",
                  ]
                    .filter(Boolean)
                    .join(" ")}
            </em>
          </p>
        ))}
      </div>
    </aside>
  );
}

function Chat({ s, chat }: { s: SessionData; chat: ChatData }): JSX.Element {
  const { backend, toast } = useUi();
  const [text, type] = useState("");
  const [mine, sent] = useState<{ id: string; text: string }[]>([]);
  const list = useRef<HTMLDivElement>(null);
  const low = useRef(true);
  const waits = s.state !== "run";
  const known = new Set(chat.items.filter((i) => i.k === "you").map((i) => i.text));
  const pending = mine.filter((m) => !known.has(m.text));
  // Stays at the end while the user is there, and leaves the page alone when they read further up.
  useLayoutEffect(() => {
    const e = list.current;
    if (e !== null && low.current) e.scrollTop = e.scrollHeight;
  });
  const send = (): void => {
    const words = text.trim();
    if (words === "") return;
    const id = crypto.randomUUID();
    sent((l) => [...l, { id, text: words }]);
    type("");
    low.current = true;
    backend.act({ do: "send", session: s.id, text: words, id }).catch(() => {
      sent((l) => l.filter((m) => m.id !== id));
      type(words);
      toast("devbox did not take the message");
    });
  };
  return (
    <div class="chat">
      <div
        class="msgs"
        ref={list}
        onScroll={(e) => {
          const t = e.currentTarget;
          low.current = t.scrollHeight - t.scrollTop - t.clientHeight < 60;
        }}
      >
        <span class="push" />
        {chat.items.map((i) => (
          <Item key={i.id} item={i} s={s} />
        ))}
        {pending.map((m) => (
          <div class="msg" key={m.id}>
            {m.text}
          </div>
        ))}
      </div>
      <form
        class="comp"
        onSubmit={(e) => {
          e.preventDefault();
          send();
        }}
      >
        <textarea
          rows={1}
          value={text}
          aria-label={`Message ${AGENT[s.agent]}`}
          placeholder={`Message ${AGENT[s.agent]}`}
          onInput={(e) => {
            type(e.currentTarget.value);
            const t = e.currentTarget;
            t.style.height = "auto";
            t.style.height = `${String(Math.min(160, t.scrollHeight))}px`;
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
              e.preventDefault();
              send();
            }
          }}
        />
        <div class="r">
          <span class="chip">{chat.model}</span>
          <span class="chip">{chat.effort}</span>
          {waits || text !== "" ? (
            <button type="submit" class="ib p" aria-label="Send">
              {ICON.up}
            </button>
          ) : (
            <button
              type="button"
              class="ib"
              aria-label="Stop"
              onClick={() => {
                void backend.act({ do: "interrupt", session: s.id }).catch(() => {
                  toast("It did not stop");
                });
              }}
            >
              {ICON.stop}
            </button>
          )}
        </div>
      </form>
    </div>
  );
}

function Item({ item, s }: { item: ChatItem; s: SessionData }): JSX.Element {
  const { backend, toast } = useUi();
  const [sent, send] = useState(false);
  const old = useRef(performance.now());
  switch (item.k) {
    case "you":
      return <div class="msg">{item.text}</div>;
    case "comments":
      return (
        <div class="msg mc">
          <b>
            {ICON.comment}
            {item.texts.length} comments on {item.doc}
          </b>
          {item.texts.map((t) => (
            <span key={t}>{t}</span>
          ))}
        </div>
      );
    case "say":
      return <Say text={item.text} streaming={item.streaming === true} />;
    case "tools":
      return (
        <div class="tools">
          {item.tools.map((t) => (
            <ToolRow key={t.id} t={t} />
          ))}
        </div>
      );
    case "ask":
      return (
        <div
          class={`ask ${performance.now() - old.current < 50 ? "new" : ""}`}
          style={{ position: "relative" }}
        >
          <b>{item.ask.text}</b>
          <div class="chips">
            {item.ask.options.map((o, i) => (
              <button
                key={o}
                type="button"
                disabled={sent}
                class={`btn ${i === 0 ? "p" : ""}`}
                onClick={() => {
                  send(true);
                  backend
                    .act({ do: "answer", session: s.id, ask: item.ask.id, text: o })
                    .catch(() => {
                      send(false);
                      toast("devbox did not take the answer");
                    });
                }}
              >
                {o}
              </button>
            ))}
          </div>
        </div>
      );
  }
}

/** What the agent says. Words that come while it is on screen fade in one after another. */
function Say({ text, streaming }: { text: string; streaming: boolean }): JSX.Element {
  const [live] = useState(streaming);
  const had = useRef(0);
  const words = live ? text.split(/(?<=\s)/) : [];
  const from = had.current;
  useEffect(() => {
    had.current = words.length;
  });
  if (!live) return <div class="say">{rich(text)}</div>;
  return (
    <div class="say">
      {words.map((w, i) => (
        <span
          class="w"
          key={i}
          style={i >= from ? { animationDelay: `${String(Math.min(i - from, 40) * 70)}ms` } : {}}
        >
          {w}
        </span>
      ))}
      {streaming ? <span class="caret" /> : null}
    </div>
  );
}

/** Code and bold in an agent's words; everything else as it is. */
function rich(text: string): (JSX.Element | string)[] {
  return text.split(/(`[^`\n]+`|\*\*[^*\n]+\*\*)/).map((p, i) => {
    if (p.startsWith("`") && p.endsWith("`") && p.length > 2)
      return <code key={i}>{p.slice(1, -1)}</code>;
    if (p.startsWith("**") && p.length > 4) return <strong key={i}>{p.slice(2, -2)}</strong>;
    return p;
  });
}

const took = (ms: number): string => (ms < 60_000 ? `${(ms / 1000).toFixed(1)} s` : span(ms));

function ToolRow({ t }: { t: Tool }): JSX.Element {
  const [open, set] = useState(t.diff !== undefined && t.ms !== undefined);
  const was = useRef(t.ms);
  // A diff opens by itself when its tool ends.
  useEffect(() => {
    if (was.current === undefined && t.ms !== undefined && t.diff !== undefined) set(true);
    was.current = t.ms;
  }, [t.ms]);
  const running = t.ms === undefined && t.failed !== true;
  const head = (
    <>
      {running ? (
        <span class="spin" />
      ) : t.failed === true ? (
        <span class="ck bad">{ICON.warn}</span>
      ) : (
        <Tick />
      )}
      <b>{t.name}</b>
      <span>{t.arg}</span>
      <em>{t.said ?? (t.ms === undefined ? "" : took(t.ms))}</em>
    </>
  );
  if (t.diff === undefined)
    return (
      <div class="tool">
        <div class="th">{head}</div>
      </div>
    );
  return (
    <div class={`tool ${open ? "open" : ""}`}>
      <button
        type="button"
        class="th"
        aria-expanded={open}
        onClick={() => {
          set(!open);
        }}
      >
        {head}
      </button>
      <div class="tb">
        <div>
          <div class="diff">
            {t.diff.map(([op, line], i) => (
              <span key={i} class={op === "+" ? "p" : op === "-" ? "m" : ""}>
                {op} {line}
              </span>
            ))}
          </div>
        </div>
      </div>
    </div>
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
