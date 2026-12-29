import type { CSSProperties, ComponentChildren, JSX } from "preact";
import { useState } from "preact/hooks";
import { useNow, useUi } from "../context.ts";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import type { Presence } from "../motion.ts";
import { AGENT, short } from "../text.ts";
import type { Ask, Line, Session } from "../types.ts";
import { Avatar, Dot } from "../ui/icons.tsx";

export type Asking = Session & { ask: Ask };

/** A question of an agent: the first in full with its answers, the others as rows. */
export function Need({ s, lead, is }: { s: Asking; lead: boolean; is: Presence }): JSX.Element {
  const { backend, go, toast, refused } = useUi();
  const now = useNow();
  const [sent, send] = useState(false);
  const open = (): void => {
    go(`/sessions/${s.id}`, "push");
  };
  const [q] = s.ask.questions;
  // Several questions, or several answers, are for the session's own card.
  const quick = s.ask.questions.length === 1 && q?.many !== true ? (q?.options ?? []) : [];
  const answer = (text: string): void => {
    if (sent) return;
    send(true);
    backend
      .act({ do: "answer", session: s.id, ask: s.ask.id, answers: [[text]] })
      .catch((e: unknown) => {
        send(false);
        refused();
      });
  };
  const stopped = s.ask.stopped === true;
  return (
    <article
      class={`need ${lead ? "lead" : ""} ${is}`}
      data-key={s.id}
      data-fold=""
      style={stopped ? { "--tone": "var(--cor)" } : {}}
    >
      <div class="nh">
        <Avatar kind={s.agent} />
        <button type="button" class="nt plain" onClick={open}>
          <b>{s.title}</b>
          <small>{lead ? `${s.place} · ${AGENT[s.agent]}` : q?.text}</small>
        </button>
        <div class="rt">
          <span>{short(now - s.ask.at)}</span>
          <button type="button" class="btn" onClick={open}>
            {stopped ? "Open" : "Reply"}
          </button>
        </div>
      </div>
      <p class="q">{q?.text}</p>
      <div class="ans">
        {stopped ? (
          <button type="button" class="btn p" onClick={open}>
            Open
          </button>
        ) : (
          <>
            {quick.map(({ label: o }, i) => (
              <button
                key={o}
                type="button"
                class={`btn ${i === 0 ? "p" : ""}`}
                disabled={sent}
                onClick={() => {
                  answer(o);
                }}
              >
                {o}
              </button>
            ))}
            <button type="button" class={`btn ${quick.length === 0 ? "p" : ""}`} onClick={open}>
              Reply
            </button>
          </>
        )}
      </div>
    </article>
  );
}

export function SessionRow({
  s,
  is = "",
  right,
}: {
  s: Session;
  is?: Presence;
  right?: ComponentChildren;
}): JSX.Element {
  const { go } = useUi();
  return (
    <button
      type="button"
      class={`row ${s.state} ${is}`}
      data-key={s.id}
      data-of={`sessions/${s.id}`}
      onClick={() => {
        go(`/sessions/${s.id}`, "push");
      }}
    >
      <Avatar kind={s.agent} />
      <span>
        <b>{s.title}</b>
        <small>
          {s.place} · <Status text={s.status} />
        </small>
      </span>
      <span class="rt">
        {right}
        {s.state === "run" ? <Pulse /> : <Dot state={s.state} />}
      </span>
    </button>
  );
}

/** That something is at work: a signal that runs. */
export const Pulse = (): JSX.Element => (
  <span class="pulse9" aria-hidden="true">
    <i />
    <i />
    <i />
    <i />
  </span>
);

/** DevRex looks over the edge of a card, at what is on it. */
export const Perch = ({ clip = "watch" }: { clip?: ClipName }): JSX.Element => (
  <span class="perch9" aria-hidden="true">
    <Mech clip={clip} look={{ x: -0.5, y: 0.9 }} />
  </span>
);

/** A session's status; a new one fades in over the old. */
export const Status = ({ text }: { text: string }): JSX.Element => (
  <span class="lbl2" key={text}>
    {text}
  </span>
);

const TAG = { dim: "s", ok: "u", ask: "q", bad: "em" } as const;
export const Preview = ({ lines }: { lines: Line[] }): JSX.Element => (
  <div class="pv" aria-hidden="true">
    {lines.map((line, i) => (
      <span key={i}>
        {line.map(([text, tone], j) => {
          if (tone === undefined) return text;
          const Tag = TAG[tone];
          return <Tag key={j}>{text}</Tag>;
        })}
        {i < lines.length - 1 ? "\n" : ""}
      </span>
    ))}
  </div>
);

export const Activity = ({ values }: { values: number[] }): JSX.Element => (
  <div class="act on" aria-hidden="true">
    {values.map((v, i) => (
      <i key={i} style={{ "--i": String(i), "--v": String(v) } as CSSProperties} />
    ))}
  </div>
);
