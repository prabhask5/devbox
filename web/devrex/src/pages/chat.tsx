import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useNow, useUi } from "../context.ts";
import { useLive } from "../store.ts";
import { AGENT, plural, span } from "../text.ts";
import type { Ask, Chat as ChatData, ChatItem, Question, Session, Shot, Tool } from "../types.ts";
import { Empty } from "../ui/empty.tsx";
import { Eyes } from "../ui/eyes.tsx";
import { ICON, Tick } from "../ui/icons.tsx";
import { say, unsay } from "../ui/slip.tsx";
import { Perch } from "./cards.tsx";
import { Composer } from "./composer.tsx";

/** A session's conversation, or one of its subagents'. */
export function Chat({ s, chat }: { s: Session; chat: ChatData }): JSX.Element {
  const [sub, open] = useState<string>();
  const [mine, sent] = useState<{ id: string; text: string }[]>([]);
  const known = new Set(chat.items.map((i) => i.id));
  const pending = mine.filter((m) => !known.has(m.id));
  // What has arrived is the chat's from then on, also when the chat lets go of its oldest.
  useEffect(() => {
    if (pending.length < mine.length) sent(pending);
  });
  const parent = chat.items
    .flatMap((i) => (i.k === "subs" ? i.subs : []))
    .find((x) => x.id === sub);
  if (parent !== undefined) {
    return (
      <Sub
        s={s}
        sub={parent}
        back={() => {
          open(undefined);
        }}
      />
    );
  }
  return (
    <div class="chat">
      <Messages items={chat.items} s={s} sub={open} more={pending} machine={chat.machine} />
      <Composer
        s={s}
        chat={chat}
        dead={s.state === "stop"}
        sent={(id, text) => {
          sent((l) => [...l, { id, text }]);
          return () => {
            sent((l) => l.filter((m) => m.id !== id));
          };
        }}
      />
    </div>
  );
}

function Sub({
  s,
  sub,
  back,
}: {
  s: Session;
  sub: { id: string; title: string; since: number; ended?: number };
  back: () => void;
}): JSX.Element {
  const { backend } = useUi();
  const now = useNow(1000);
  const { value } = useLive<ChatItem[]>(backend, `sessions/${s.id}/subagents/${sub.id}`);
  return (
    <div class="chat in8">
      <div class="subbar">
        <button type="button" onClick={back}>
          {ICON.back}
          {s.title}
        </button>
        <b>{sub.title}</b>
        <span>{span((sub.ended ?? now) - sub.since)}</span>
      </div>
      <Messages items={value ?? []} s={s} />
      <div class="repb">It reports back to {AGENT[s.agent]}</div>
    </div>
  );
}

function Messages({
  items,
  s,
  sub,
  more = [],
  machine,
}: {
  items: ChatItem[];
  s: Session;
  sub?: (id: string) => void;
  machine?: ChatData["machine"];
  more?: { id: string; text: string }[];
}): JSX.Element {
  const list = useRef<HTMLDivElement>(null);
  const low = useRef(true);
  // Stays at the end while the user is there, and leaves the page alone when they read further up.
  useLayoutEffect(() => {
    const e = list.current;
    if (e !== null && low.current) e.scrollTop = e.scrollHeight;
  });
  useEffect(() => {
    low.current = true;
  }, [more.length]);
  // What is being read does not move: that there is more is said, with a way to it.
  const had = useRef({ count: items.length, more: 0 });
  useEffect(() => {
    const h = had.current;
    const came = items.length - h.count;
    h.count = items.length;
    if (low.current) h.more = 0;
    else if (came > 0) {
      h.more += came;
      say({
        text: `${String(h.more)} more ${plural(h.more, "message")}.`,
        key: "more",
        closes: true,
        button: {
          label: "Show",
          do: () => {
            low.current = true;
            h.more = 0;
            const e = list.current;
            e?.scrollTo({ top: e.scrollHeight, behavior: "smooth" });
          },
        },
      });
    }
  }, [items.length]);
  useEffect(
    () => () => {
      unsay("more");
    },
    [],
  );
  return (
    <div
      class="msgs"
      ref={list}
      onScroll={(e) => {
        const t = e.currentTarget;
        low.current = t.scrollHeight - t.scrollTop - t.clientHeight < 60;
        if (low.current && had.current.more > 0) {
          had.current.more = 0;
          unsay("more");
        }
      }}
    >
      <div class="push">
        {sub !== undefined &&
        (s.state === "run"
          ? // (A second message, or an answer, is said to an agent that is there.)
            items.length < 2 && items.every((i) => i.k === "you")
          : items.length === 0 && more.length === 0) ? (
          <First s={s} />
        ) : null}
      </div>
      {items.map((i) => (
        <Item key={i.id} item={i} s={s} sub={sub} machine={machine} />
      ))}
      {more.map((m) => (
        <div class="msg" key={m.id}>
          {m.text}
        </div>
      ))}
      {s.state === "run" && sub !== undefined ? <Busy s={s} items={items} /> : null}
    </div>
  );
}

/** Nothing is said yet: DevRex brings the copy of the repository, or waits for the first word. */
const First = ({ s }: { s: Session }): JSX.Element =>
  s.state === "run" ? (
    <Empty
      small
      scene="belt"
      title={`${AGENT[s.agent]} is on its way`}
      about={s.repo === undefined ? "It starts here." : `With its own copy of ${s.repo}.`}
    />
  ) : (
    <Empty
      small
      scene="prompt"
      title="Nothing is said yet"
      about="Tell it what to do. It has its own copy to do it in."
    />
  );

/** What the agent does now, and for how long: under everything it said, while it works. */
function Busy({ s, items }: { s: Session; items: ChatItem[] }): JSX.Element | null {
  const last = items.at(-1);
  const now = useNow(1000);
  const since = useRef({ of: "", at: now });
  const of = `${s.status}${last?.id ?? ""}`;
  if (since.current.of !== of) since.current = { of, at: now };
  // Its words come letter by letter: that says enough.
  if (last?.k === "say" && last.streaming === true) return null;
  return (
    <div class="busy9">
      <Eyes mood="work" />
      <span key={s.status}>{s.status}</span>
      <em>{span(now - since.current.at)}</em>
    </div>
  );
}

function Item({
  item,
  s,
  sub,
  machine,
}: {
  item: ChatItem;
  s: Session;
  machine: ChatData["machine"];
  sub: ((id: string) => void) | undefined;
}): JSX.Element {
  const { go, phone } = useUi();
  switch (item.k) {
    case "you":
      return (
        <div class="msg">
          {(item.images ?? []).length === 0 ? null : (
            <span class="atts">
              {(item.images ?? []).map((src) => (
                <span key={src}>
                  <img src={src} alt="" />
                </span>
              ))}
            </span>
          )}
          {item.text}
        </div>
      );
    case "comments":
      return (
        <div class={`msg mc ${item.fresh === true ? "in" : ""}`}>
          <b>
            {ICON.comment}
            {item.texts.length} {plural(item.texts.length, "comment")} on {item.artifact}
          </b>
          {item.texts.map((t) => (
            <span key={t}>{t}</span>
          ))}
        </div>
      );
    case "say":
      return (
        <Say text={item.text} streaming={item.streaming === true} quiet={item.quiet === true} />
      );
    case "tools":
      return (
        <div class="tools">
          {item.tools.map((t) => (
            <ToolRow
              key={t.id}
              t={t}
              s={s}
              waits={
                machine?.state === "waits" && machine.step === t.id && runs(t) ? machine : undefined
              }
            />
          ))}
        </div>
      );
    case "ask":
      return <Asked ask={item.ask} s={s} />;
    case "subs":
      return <Subs subs={item.subs} open={sub} />;
    case "shots":
      return (
        <>
          <Strip
            shots={item.first}
            open={() => {
              go(`/sessions/${s.id}/screens`, phone ? "push" : "swap");
            }}
          />
          <button
            type="button"
            class="nowr plain"
            style={{ alignSelf: "flex-start" }}
            onClick={() => {
              go(`/sessions/${s.id}/screens`, phone ? "push" : "swap");
            }}
          >
            {ICON.image}
            {item.count} {plural(item.count, "screen")}
            {item.changed === 0 ? "" : `, ${String(item.changed)} changed since last time`}
          </button>
        </>
      );
    case "note":
      return (
        <div class="nowr">
          {item.icon === "stop" ? ICON.stop : ICON.clock}
          {item.text}
        </div>
      );
    case "dead":
      return <Dead item={item} s={s} />;
  }
}

export const Strip = ({ shots, open }: { shots: Shot[]; open: () => void }): JSX.Element => (
  <button type="button" class="strip plain" onClick={open} aria-label="See the screens">
    {shots.map((x) => (
      <span key={x.id} class="pic">
        <img src={x.src} alt={x.name} loading="lazy" />
      </span>
    ))}
  </button>
);

function Dead({ item, s }: { item: ChatItem & { k: "dead" }; s: Session }): JSX.Element {
  const { backend, refused } = useUi();
  const [busy, set] = useState(false);
  const [last, show] = useState(false);
  const old = useRef(performance.now());
  const at = new Date(item.at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  return (
    <div class={`ask dead ${performance.now() - old.current < 50 ? "new" : ""}`}>
      <Perch clip="fault" />
      <b>{AGENT[item.agent]} stopped unexpectedly</b>
      <p>
        Its program ended at {at}
        {item.text === "" ? " with no error" : ""}. Everything it wrote is still here, and it can go
        on from its last message.
      </p>
      {last ? <pre class="cde">{item.text === "" ? "It printed nothing." : item.text}</pre> : null}
      <div class="chips">
        <button
          type="button"
          class="btn p"
          disabled={busy}
          onClick={() => {
            set(true);
            backend.act({ do: "resume", session: s.id }).catch(() => {
              set(false);
              refused();
            });
          }}
        >
          Resume
        </button>
        <button
          type="button"
          class="btn"
          aria-expanded={last}
          onClick={() => {
            show(!last);
          }}
        >
          Its last output
        </button>
      </div>
    </div>
  );
}

function Subs({
  subs,
  open,
}: {
  subs: (ChatItem & { k: "subs" })["subs"];
  open: ((id: string) => void) | undefined;
}): JSX.Element {
  const now = useNow(1000);
  const done = subs.filter((x) => x.ended !== undefined).length;
  return (
    <div class="subs">
      <div class="sh">
        {subs.length} {plural(subs.length, "subagent")}
        <span>{done} done</span>
      </div>
      {subs.map((x) => (
        <button
          type="button"
          class="sub"
          key={x.id}
          onClick={() => {
            open?.(x.id);
          }}
        >
          {x.ended === undefined ? <span class="spin" /> : <Tick />}
          <span>
            <b>{x.title}</b>
            <small>{x.now}</small>
          </span>
          <em>{took((x.ended ?? now) - x.since)}</em>
          {ICON.forward}
        </button>
      ))}
    </div>
  );
}

/** Questions of an agent, one card after another; the answers go together. */
function Asked({ ask, s }: { ask: Ask; s: Session }): JSX.Element {
  const { backend, refused } = useUi();
  const [at, step] = useState(0);
  const [answers, set] = useState<string[][]>(() => ask.questions.map(() => []));
  const [own, write] = useState("");
  const [sent, send] = useState(false);
  const old = useRef(performance.now());
  const q: Question | undefined = ask.questions[at];
  if (q === undefined) return <></>;
  const chosen = answers[at] ?? [];
  const next = (mine: string[]): void => {
    const all = answers.map((a, i) => (i === at ? mine : a));
    set(all);
    write("");
    if (at + 1 < ask.questions.length) {
      step(at + 1);
      return;
    }
    send(true);
    backend.act({ do: "answer", session: s.id, ask: ask.id, answers: all }).catch(() => {
      send(false);
      refused();
    });
  };
  const fresh = performance.now() - old.current < 50 ? "new" : "";
  const plain =
    ask.questions.length === 1 && q.many !== true && q.options.every((o) => o.note === undefined);
  if (plain) {
    return (
      <div class={`ask ${fresh}`}>
        <b>{q.text}</b>
        <div class="chips">
          {q.options.map((o, i) => (
            <button
              key={o.label}
              type="button"
              disabled={sent}
              class={`btn ${i === 0 ? "p" : ""}`}
              onClick={() => {
                next([o.label]);
              }}
            >
              {o.label}
            </button>
          ))}
        </div>
      </div>
    );
  }
  return (
    <div class={`ask ${fresh}`} key={at}>
      <b>{q.text}</b>
      <div class="opts" role={q.many === true ? "group" : "radiogroup"}>
        {q.options.map((o) => {
          const on = chosen.includes(o.label);
          return (
            <button
              type="button"
              key={o.label}
              role={q.many === true ? "checkbox" : "radio"}
              aria-checked={on}
              class={`opt ${on ? "on" : ""} ${q.many === true ? "" : "o1"}`}
              onClick={() => {
                set((l) =>
                  l.map((a, i) =>
                    i !== at
                      ? a
                      : q.many === true
                        ? on
                          ? a.filter((x) => x !== o.label)
                          : [...a, o.label]
                        : [o.label],
                  ),
                );
              }}
            >
              <i>{on ? ICON.tick : null}</i>
              <span>
                {o.label}
                {o.note === undefined ? null : <small>{o.note}</small>}
              </span>
            </button>
          );
        })}
      </div>
      <input
        class="own"
        value={own}
        placeholder="Something else…"
        aria-label="Something else"
        onInput={(e) => {
          write(e.currentTarget.value);
        }}
      />
      <div class="ft">
        <span>
          {ask.questions.length === 1 ? "" : `${String(at + 1)} of ${String(ask.questions.length)}`}
        </span>
        <button
          type="button"
          class="btn p"
          disabled={sent || (chosen.length === 0 && own.trim() === "")}
          onClick={() => {
            next(own.trim() === "" ? chosen : [...(q.many === true ? chosen : []), own.trim()]);
          }}
        >
          {at + 1 < ask.questions.length ? "Next" : "Send"}
        </button>
      </div>
    </div>
  );
}

/** What the agent says. Words that come while it is on screen fade in one after another. */
function Say({
  text,
  streaming,
  quiet,
}: {
  text: string;
  streaming: boolean;
  quiet: boolean;
}): JSX.Element {
  const [live] = useState(streaming);
  const had = useRef(0);
  const words = live ? text.split(/(?<=\s)/) : [];
  const from = had.current;
  useEffect(() => {
    had.current = words.length;
  });
  if (!live) return <div class={`say ${quiet ? "faint" : ""}`}>{rich(text)}</div>;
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

const took = (ms: number): string => {
  if (ms < 10_000) return `${(ms / 1000).toFixed(1).replace(/\.0$/, "")} s`;
  const s = Math.round(ms / 1000);
  if (s < 60) return `${String(s)} s`;
  return `${String(Math.floor(s / 60))} min${s % 60 === 0 ? "" : ` ${String(s % 60)} s`}`;
};

export const DiffLines = ({ lines }: { lines: [op: string, text: string][] }): JSX.Element => (
  <div class="diff">
    {lines.map(([op, line], i) => (
      <span key={i} class={op === "+" ? "p" : op === "-" ? "m" : ""}>
        {op === "@" ? line : `${op} ${line}`}
      </span>
    ))}
  </div>
);

/** Whether a step has not ended. */
const runs = (t: Tool): boolean =>
  t.ms === undefined && t.failed !== true && t.stopped !== true && t.said === undefined;

/** What waits for a machine can go to devbox, and no step in the chat that runs has the button. */
export const alone = (chat: ChatData): boolean =>
  chat.machine?.here === true &&
  !chat.items.some(
    (i) => i.k === "tools" && i.tools.some((t) => t.id === chat.machine?.step && runs(t)),
  );

/** Sends what waits for a machine of GitHub's to devbox. */
export function RunHere({ s }: { s: Session }): JSX.Element {
  const { backend, refused } = useUi();
  const [sent, send] = useState(false);
  return (
    <button
      type="button"
      class="btn here"
      disabled={sent}
      onClick={() => {
        send(true);
        backend.act({ do: "here", session: s.id }).catch(() => {
          send(false);
          refused();
        });
      }}
    >
      Run on devbox
    </button>
  );
}

function ToolRow({
  t,
  s,
  waits,
}: {
  t: Tool;
  s: Session;
  waits: ChatData["machine"];
}): JSX.Element {
  const { go } = useUi();
  const now = useNow();
  const [open, set] = useState(t.diff !== undefined && t.ms !== undefined);
  const was = useRef(t.ms);
  // A diff opens by itself when its tool ends.
  useEffect(() => {
    if (was.current === undefined && t.ms !== undefined && t.diff !== undefined) set(true);
    was.current = t.ms;
  }, [t.ms]);
  const running = runs(t);
  const time = t.ms === undefined ? "" : took(t.ms);
  const head = (
    <>
      {running ? (
        <span class="spin" />
      ) : t.stopped === true ? (
        <span class="stopd">{ICON.stop}</span>
      ) : t.failed === true ? (
        <span class="ck bad">{ICON.cross}</span>
      ) : (
        <Tick />
      )}
      <b>{t.name}</b>
      <span>
        {waits !== undefined ? (
          <span class="where">
            {ICON.cloud}
            waits for GitHub
          </span>
        ) : t.where === undefined ? null : (
          <span class="where">
            {t.where === "github" ? ICON.cloud : ICON.mac}
            {t.where === "github" ? "GitHub" : "GitHub’s Mac"}
          </span>
        )}
        {t.artifact === undefined ? t.arg : <span class="dl">{t.arg}</span>}
      </span>
      <em>
        {t.stopped === true
          ? "stopped"
          : t.failed === true
            ? `failed${time === "" ? "" : `, ${time}`}`
            : waits !== undefined
              ? span(now - waits.since)
              : (t.said ?? time)}
      </em>
    </>
  );
  const artifact = t.artifact;
  if (artifact !== undefined) {
    return (
      <div class="tool">
        <button
          type="button"
          class="th"
          onClick={() => {
            go(`/artifacts/${artifact}`, "push");
          }}
        >
          {head}
        </button>
      </div>
    );
  }
  if (t.diff === undefined)
    return (
      <div class="tool">
        <div class="th">{head}</div>
        {waits?.here === true ? <RunHere s={s} /> : null}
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
          <DiffLines lines={t.diff} />
        </div>
      </div>
    </div>
  );
}
