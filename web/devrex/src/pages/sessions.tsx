import type { JSX } from "preact";
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { useNow, usePart, useUi } from "../context.ts";
import type { SceneName } from "../mech/scenes.ts";
import { useFlip, usePresence } from "../motion.ts";
import { clock } from "../text.ts";
import type { Schedule, Session } from "../types.ts";
import { Empty } from "../ui/empty.tsx";
import { Avatar, Dot, ICON } from "../ui/icons.tsx";
import { Block, Choice, Head, Page, ShapeCard, ShapeHead, ShapeRows, Switch } from "../ui/kit.tsx";
import { WhileAsleep } from "../ui/shell.tsx";
import { Preview, Pulse, SessionRow, Status } from "./cards.tsx";
import { AsleepPill } from "./artifacts.tsx";
import { NewButton } from "./dashboard.tsx";
import { ScheduleSheet } from "./sheets.tsx";

const FILTERS = ["All", "Running", "Needs you", "Agents", "Terminals", "Scheduled"] as const;
export type Filter = (typeof FILTERS)[number];

const MATCH: Record<Filter, (s: Session) => boolean> = {
  All: () => true,
  Running: (s) => s.state === "run",
  "Needs you": (s) => s.state === "need",
  Agents: (s) => s.agent !== "tm",
  Terminals: (s) => s.agent === "tm",
  Scheduled: () => false,
};

export function Sessions({ first = "All" }: { first?: Filter }): JSX.Element {
  const { phone, backend } = useUi();
  const all = usePart((s) => s.sessions);
  const [filter, pick] = useState<Filter>(first);
  useEffect(() => backend.need("sessions"), []);
  useEffect(() => {
    pick(first);
  }, [first]);
  return (
    <Page ready={all !== undefined} of={["sessions"]} shape={<Shape phone={phone} />}>
      {all === undefined ? null : <List all={all} filter={filter} pick={pick} />}
    </Page>
  );
}

function List({
  all,
  filter,
  pick,
}: {
  all: Session[];
  filter: Filter;
  pick: (f: Filter) => void;
}): JSX.Element {
  const { phone } = useUi();
  const list = useMemo(() => all.filter(MATCH[filter]), [all, filter]);
  const running = all.filter((s) => s.state === "run").length;
  const waiting = all.filter((s) => s.state === "need").length;
  const paused = all.find((s) => s.resumes !== undefined);
  const about = [
    `${String(all.length)} open`,
    ...(running > 0 ? [`${String(running)} running`] : []),
    ...(waiting > 0 ? [`${String(waiting)} waiting on you`] : []),
  ].join(", ");
  return (
    <>
      <Head
        title="Sessions"
        {...(phone ? { right: <AsleepPill short /> } : { about, right: <NewButton /> })}
      />
      {paused?.resumes === undefined ? null : (
        <div class="banner a drop" role="status">
          {ICON.clock}
          <span>
            {{ cc: "Claude Code", cx: "Codex", oc: "opencode", tm: "" }[paused.agent]} hit its usage
            limit. {paused.title} is paused and resumes at{" "}
            {new Date(paused.resumes).toLocaleTimeString("en-GB", {
              hour: "2-digit",
              minute: "2-digit",
            })}{" "}
            by itself.
          </span>
        </div>
      )}
      <WhileAsleep>
        <div class="it" style={{ marginBottom: "14px", flexShrink: 0 }}>
          <Choice<Filter> options={FILTERS} value={filter} pick={pick} />
        </div>
        {filter === "Scheduled" ? <Scheduled /> : <Cards list={list} filter={filter} />}
      </WhileAsleep>
    </>
  );
}

/** What each list says when nothing is in it, and what DevRex does meanwhile. */
const NONE: Record<Filter, { scene: SceneName; title: string; about: string }> = {
  All: {
    scene: "bays",
    title: "Every bay is free",
    about: "Start a session, and an agent goes to work in a copy of your repository.",
  },
  Running: {
    scene: "nut",
    title: "Nothing is running",
    about: "Every session has done its part. This is what DevRex does with a quiet minute.",
  },
  "Needs you": {
    scene: "lamps",
    title: "Nobody is waiting on you",
    about: "When an agent has a question, its lamp goes on here and on your phone.",
  },
  Agents: {
    scene: "pads",
    title: "No agent is on its pad",
    about: "Claude Code, Codex and opencode start from here, each in its own copy.",
  },
  Terminals: {
    scene: "prompt",
    title: "No terminal is open",
    about: "A shell on devbox, which stays open while you are away.",
  },
  Scheduled: {
    scene: "clock",
    title: "Nothing runs by itself yet",
    about: "Make one here, or ask an agent to. devbox wakes for it and sleeps again.",
  },
};

// Past this many, only the cards near the screen are drawn.
const MANY = 60;

function Cards({ list, filter }: { list: Session[]; filter: Filter }): JSX.Element {
  const { phone, go, begin } = useUi();
  const box = useRef<HTMLDivElement>(null);
  const shown = usePresence(list, (s) => s.id, filter);
  const part = useWindow(box, shown.length, phone ? 64 : 140 + 12, phone ? 1 : 3);
  useFlip(box, shown.length > MANY ? 0 : shown.map((x) => x.item.id + x.is).join() + filter);
  if (shown.length === 0) {
    const e = NONE[filter];
    return (
      <Empty key={filter} scene={e.scene} title={e.title} about={e.about}>
        {filter === "Needs you" || filter === "Scheduled" ? undefined : (
          <button
            type="button"
            class="btn p"
            onClick={() => {
              begin(filter === "Terminals" ? { terminal: true } : {});
            }}
          >
            {ICON.plus}
            {filter === "Terminals" ? "New terminal" : "New session"}
          </button>
        )}
      </Empty>
    );
  }
  const some = shown.slice(part.from, part.to);
  const pad = { paddingTop: `${String(part.before)}px`, paddingBottom: `${String(part.behind)}px` };
  if (phone) {
    return (
      <div class="card sl it" ref={box} data-flip="" style={pad}>
        {some.map((x) => (
          <SessionRow key={x.item.id} s={x.item} is={x.is} />
        ))}
      </div>
    );
  }
  return (
    <div class="sgrid sl it" ref={box} data-flip="" style={pad}>
      {some.map(({ item: s, is }) => (
        <button
          key={s.id}
          type="button"
          class={`sc ${s.state} ${is}`}
          data-of={`sessions/${s.id}`}
          data-key={s.id}
          onClick={(e) => {
            go(`/sessions/${s.id}`, "swap", e.currentTarget.getBoundingClientRect());
          }}
        >
          <Preview lines={s.preview} />
          <span class="t">
            <Avatar kind={s.agent} />
            <span class="nt">
              <b>{s.title}</b>
              <small>
                <span class="st" style={{ fontWeight: 450 }}>
                  {s.state === "run" ? <Pulse /> : <Dot state={s.state} />}
                  <Status text={s.status} />
                </span>
              </small>
            </span>
          </span>
        </button>
      ))}
    </div>
  );
}

const REPEATS = { daily: "Every day", weekdays: "Weekdays" } as const;
const WEEK = ["Sundays", "Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays"];
const when = (s: Schedule): string =>
  `${s.repeat === "once" ? "Once" : s.repeat === "weekly" ? (WEEK[s.day ?? 1] ?? "") : REPEATS[s.repeat]}, ${s.at}`;

/** The day and the time of what comes: "Tomorrow 07:00", "Mon 28 Dec". */
function coming(t: number, now: number): string {
  const days = Math.round(
    (new Date(t).setHours(0, 0, 0, 0) - new Date(now).setHours(0, 0, 0, 0)) / 86_400_000,
  );
  if (days <= 0) return `today ${clock(t)}`;
  if (days === 1) return `tomorrow ${clock(t)}`;
  return new Date(t)
    .toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" })
    .replace(",", "");
}

/** What runs by itself, with its next time and a switch. */
function Scheduled(): JSX.Element {
  const { phone, backend, toast, refused, sheet, begin } = useUi();
  const list = usePart((s) => s.schedules);
  const now = useNow();
  useEffect(() => backend.need("schedules"), []);
  if (list === undefined)
    return (
      <ShapeCard i={0} style={{ padding: "0 14px" }}>
        <ShapeRows n={3} />
      </ShapeCard>
    );
  if (list.length === 0)
    return (
      <Empty scene={NONE.Scheduled.scene} title={NONE.Scheduled.title} about={NONE.Scheduled.about}>
        <button
          type="button"
          class="btn p"
          onClick={() => {
            begin({ later: true });
          }}
        >
          {ICON.clock}New schedule
        </button>
      </Empty>
    );
  return (
    <>
      <div class="card sl it">
        {list.map((s) => (
          <div class="row" key={s.id} data-key={s.id}>
            <Avatar kind={s.agent} />
            <button
              type="button"
              class="plain"
              onClick={() => {
                sheet(
                  (close) => <ScheduleSheet close={close} first={s} />,
                  "Change the schedule",
                  500,
                );
              }}
            >
              <b>{s.title}</b>
              <small>
                {when(s)} ·{" "}
                {s.on ? `next ${s.next === undefined ? "soon" : coming(s.next, now)}` : "off"}
              </small>
            </button>
            <div class="rt">
              {phone ? null : (
                <button
                  type="button"
                  class="btn"
                  onClick={() => {
                    backend.act({ do: "schedule-run", id: s.id }).then(
                      () => {
                        toast(`${s.title} starts`);
                      },
                      () => {
                        refused();
                      },
                    );
                  }}
                >
                  Run now
                </button>
              )}
              <Switch
                label={`${s.title} is on`}
                on={s.on}
                set={(on) => {
                  backend.act({ do: "schedule", schedule: { ...s, on } }).catch(() => {
                    refused();
                  });
                }}
              />
            </div>
          </div>
        ))}
      </div>
      <p class="note2 it">
        Each run is a session of its own. It wakes devbox, works, and lets it sleep again.
      </p>
    </>
  );
}

/** Which rows of a long list are near the screen. */
function useWindow(
  box: { current: HTMLElement | null },
  n: number,
  high: number,
  across: number,
): { from: number; to: number; before: number; behind: number } {
  const [at, set] = useState({ from: 0, to: 30 });
  useEffect(() => {
    if (n <= MANY || box.current === null) return;
    const list = box.current;
    const scroller = list.closest("[data-scroll]");
    if (scroller === null) return;
    const look = (): void => {
      const top = scroller.getBoundingClientRect().top - list.getBoundingClientRect().top;
      const first = Math.max(0, Math.floor(top / high) - 6);
      const last = Math.ceil((top + scroller.clientHeight) / high) + 6;
      set((had) =>
        had.from === first * across && had.to === last * across
          ? had
          : { from: first * across, to: last * across },
      );
    };
    look();
    scroller.addEventListener("scroll", look, { passive: true });
    return () => {
      scroller.removeEventListener("scroll", look);
    };
  }, [n > MANY, high, across]);
  if (n <= MANY) return { from: 0, to: n, before: 0, behind: 0 };
  const rows = Math.ceil(n / across);
  return {
    ...at,
    before: (at.from / across) * high,
    behind: Math.max(0, rows - at.to / across) * high,
  };
}

function Shape({ phone }: { phone: boolean }): JSX.Element {
  return (
    <>
      <ShapeHead />
      <Block w={phone ? 330 : 400} h={38} style={{ borderRadius: "19px", marginBottom: "14px" }} />
      {phone ? (
        <ShapeCard i={0} style={{ padding: "0 14px" }}>
          <ShapeRows n={7} />
        </ShapeCard>
      ) : (
        <div class="sgrid">
          {[0, 1, 2, 3, 4, 5, 6, 7].map((i) => (
            <ShapeCard key={i} i={i}>
              <div style={{ background: "var(--term)", height: "82px", margin: "-16px -16px 0" }} />
              <div
                class="skr"
                style={{ gridTemplateColumns: "34px 1fr", height: "58px", marginBottom: "-16px" }}
              >
                <span class="sk" />
                <span style={{ display: "grid", gap: "8px" }}>
                  <Block w="62%" h={13} />
                  <Block w="40%" h={10} />
                </span>
              </div>
            </ShapeCard>
          ))}
        </div>
      )}
    </>
  );
}
