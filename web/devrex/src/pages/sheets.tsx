import type { JSX } from "preact";
import { useEffect, useState } from "preact/hooks";
import { useNow, usePart, useUi } from "../context.ts";
import type { Ui } from "../context.ts";
import { plural, span } from "../text.ts";
import type { Closing, Schedule, Session } from "../types.ts";
import { ICON } from "../ui/icons.tsx";
import { Choice } from "../ui/kit.tsx";
import { alone } from "./chat.tsx";

interface Line {
  icon: JSX.Element;
  name: string;
  about?: string;
  bad?: boolean;
  press?: () => void;
}
const Lines = ({ list }: { list: Line[] }): JSX.Element => (
  <div class="goes">
    {list.map((l) => {
      const body = (
        <>
          {l.icon}
          <span>
            {l.name}
            {l.about === undefined ? null : <small>{l.about}</small>}
          </span>
        </>
      );
      return l.press === undefined ? (
        <p key={l.name} class={l.bad === true ? "bad" : ""}>
          {body}
        </p>
      ) : (
        <button type="button" key={l.name} onClick={l.press}>
          {body}
        </button>
      );
    })}
  </div>
);

/** Opens what else a session has and can do. */
export function useDetails(s: Session): () => void {
  const ui = useUi();
  return () => {
    ui.sheet((close) => <Details s={s} close={close} />, "Session details");
  };
}

function Details({ s, close }: { s: Session; close: () => void }): JSX.Element {
  const ui = useUi();
  const { backend, go, phone, sheet, toast } = ui;
  const chat = usePart((st) => st.chats[s.id]);
  const now = useNow();
  const to = (path: string): void => {
    close();
    go(path, phone ? "push" : "swap");
  };
  const list: Line[] = [];
  if (s.agent !== "tm" && chat !== undefined) {
    if (chat.todos.length > 0)
      list.push({
        icon: ICON.plan,
        name: "To-dos",
        about: `${String(chat.todos.filter((t) => t.state === "done").length)} of ${String(chat.todos.length)} done`,
        press: () => {
          sheet((shut) => <TodoSheet id={s.id} close={shut} />, "To-dos");
        },
      });
    list.push({
      icon: ICON.file,
      name: "Files",
      about: chat.files.length === 0 ? "none changed" : `${String(chat.files.length)} changed`,
      press: () => {
        to(`/sessions/${s.id}/changes`);
      },
    });
    if (chat.shots !== undefined)
      list.push({
        icon: ICON.image,
        name: "Screens",
        about: `${String(chat.shots.count)}${chat.shots.changed > 0 ? `, ${String(chat.shots.changed)} changed` : ""}`,
        press: () => {
          to(`/sessions/${s.id}/screens`);
        },
      });
    if (chat.machine !== undefined)
      list.push({
        icon: ICON.cloud,
        name: "Machine",
        about: `GitHub, ${chat.machine.system}, ${chat.machine.state === "starting" ? "starting" : `${chat.machine.state === "waits" ? "waiting" : "up"} ${span(now - chat.machine.since)}`}`,
      });
    if (alone(chat))
      list.push({
        icon: ICON.bolt,
        name: "Run on devbox",
        about: "It waits for a machine of GitHub's",
        press: () => {
          close();
          backend.act({ do: "here", session: s.id }).catch(() => {
            toast("devbox did not take that");
          });
        },
      });
    list.push({
      icon: ICON.clock,
      name: "Run it on a schedule",
      press: () => {
        sheet(
          (shut) => (
            <ScheduleSheet
              close={shut}
              first={{
                agent: s.agent,
                title: s.title,
                text: s.title,
                ...(s.repo === undefined ? {} : { repo: s.repo }),
              }}
            />
          ),
          "New session, later",
          500,
        );
      },
    });
  }
  list.push(
    {
      icon: ICON.raw,
      name: "Open in code-server",
      press: () => {
        window.open(editor(s), "_blank", "noopener");
        close();
      },
    },
    {
      icon: ICON.bin,
      name: s.agent === "tm" ? "Close terminal" : "Close session",
      press: () => {
        askClose(ui, s);
      },
    },
  );
  return (
    <>
      <h3>{s.title}</h3>
      <Lines list={list} />
    </>
  );
}

/** The session's own copy of its repository, in the editor at `code.`. */
const editor = (s: Session): string => {
  const host = location.host.replace(/^dev\./, "code.");
  const folder = s.repo === undefined ? "" : `?session=${encodeURIComponent(s.id)}`;
  return `${location.protocol}//${host}/${folder}`;
};

function TodoSheet({ id, close }: { id: string; close: () => void }): JSX.Element {
  const todos = usePart((st) => st.chats[id]?.todos) ?? [];
  return (
    <>
      <h3>To-dos</h3>
      <div class="todo">
        {todos.map((t) => (
          <div key={t.text} class={t.state === "done" ? "ok" : t.state === "now" ? "on" : ""}>
            <i>{t.state === "done" ? ICON.tick : null}</i>
            {t.text}
          </div>
        ))}
      </div>
      <div class="shf">
        <button type="button" class="btn" onClick={close}>
          Done
        </button>
      </div>
    </>
  );
}

function askClose(ui: Ui, s: Session): void {
  ui.sheet((close) => <CloseSheet s={s} close={close} />, `Close ${s.title}?`, 460);
}

/** What closing a session takes with it; what is not on GitHub is lost, and it says so first. */
function CloseSheet({ s, close }: { s: Session; close: () => void }): JSX.Element {
  const { backend, go, toast } = useUi();
  const [what, know] = useState<Closing>();
  const [bad, fail] = useState(false);
  const [busy, set] = useState(false);
  useEffect(() => {
    backend.read<Closing>(`sessions/${s.id}/closing`).then(know, () => {
      fail(true);
    });
  }, []);
  const lost = what !== undefined && what.commits + what.files > 0;
  const list: Line[] = [];
  if (what !== undefined && s.agent !== "tm") {
    const parts = [
      what.commits > 0 ? `${String(what.commits)} ${plural(what.commits, "commit")}` : "",
      what.files > 0 ? `${String(what.files)} changed ${plural(what.files, "file")}` : "",
    ].filter(Boolean);
    list.push(
      lost
        ? {
            icon: ICON.warn,
            bad: true,
            name: `${parts.join(" and ")} ${what.commits + what.files === 1 ? "is" : "are"} lost`,
            about: "They aren't on GitHub. Closing deletes them for good.",
          }
        : {
            icon: ICON.tick,
            name: "Everything is on GitHub",
            about: what.branch ?? "",
          },
    );
    if (what.repo !== undefined)
      list.push({
        icon: ICON.branch,
        name: "Its copy of the repo and its branch go",
        about: [what.repo, what.branch].filter((x) => x !== undefined).join(", "),
      });
  }
  if (what !== undefined && what.started.length > 0)
    list.push({
      icon: ICON.cloud,
      name: "What it started stops",
      about: listed(what.started),
    });
  if (s.agent !== "tm")
    list.push({
      icon: ICON.history,
      name: "Its transcript stays 7 days, its summary for good",
      about: "In History",
    });
  return (
    <>
      <h3>Close {s.title}?</h3>
      {bad ? (
        <p class="sub2">devbox did not say what would be lost. Try again in a moment.</p>
      ) : (
        <Lines list={list} />
      )}
      <div class="shf">
        <button type="button" class="btn" onClick={close}>
          Keep it open
        </button>
        <button
          type="button"
          class={`btn ${lost ? "r" : "p"}`}
          disabled={what === undefined || busy}
          onClick={() => {
            set(true);
            backend.act({ do: "end", session: s.id }).then(
              () => {
                close();
                go("/sessions", "pop");
                toast(`Closed ${s.title}`, { tick: true });
              },
              () => {
                set(false);
                toast("It was not closed");
              },
            );
          }}
        >
          {busy ? <span class="spin" /> : lost ? "Close and lose them" : "Close"}
        </button>
      </div>
    </>
  );
}

/** "A dev server, Postgres and a GitHub machine" */
const listed = (l: string[]): string => {
  const s = l.length < 2 ? l.join("") : `${l.slice(0, -1).join(", ")} and ${l.at(-1) ?? ""}`;
  return s.charAt(0).toUpperCase() + s.slice(1);
};

const REPEAT = [
  { value: "once", label: "Once" },
  { value: "daily", label: "Daily" },
  { value: "weekdays", label: "Weekdays" },
  { value: "weekly", label: "Weekly" },
] as const;
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/** A session that starts by itself. */
export function ScheduleSheet({
  close,
  first = {},
}: {
  close: () => void;
  first?: Partial<Schedule>;
}): JSX.Element {
  const { backend, toast, go, phone } = useUi();
  const settings = usePart((s) => s.settings);
  const [text, type] = useState(first.text ?? "");
  const [repeat, choose] = useState<Schedule["repeat"]>(first.repeat ?? "weekdays");
  const [at, set] = useState(first.at ?? "07:00");
  const [day, pick] = useState(first.day ?? 1);
  const [agent, take] = useState(first.agent ?? "cc");
  useEffect(() => backend.need("settings"), []);
  const kinds = settings?.agents.filter((a) => a.signedIn) ?? [];
  const names = { cc: "Claude Code", cx: "Codex", oc: "opencode", tm: "Terminal" };
  const model = first.model ?? settings?.start.model ?? "";
  const effort = first.effort ?? settings?.start.effort ?? "";
  return (
    <>
      <h3>{first.id === undefined ? "New session, later" : "Change the schedule"}</h3>
      <textarea
        class="prompt"
        value={text}
        aria-label="What should it do?"
        placeholder="What should it do?"
        style={{ marginTop: 0 }}
        onInput={(e) => {
          type(e.currentTarget.value);
        }}
      />
      <div class="fld">
        <span>Repeat</span>
        <Choice options={REPEAT} value={repeat} pick={choose} />
      </div>
      {repeat === "weekly" ? (
        <label class="fld">
          <span>On</span>
          <select
            value={String(day)}
            onChange={(e) => {
              pick(Number(e.currentTarget.value));
            }}
          >
            {DAYS.map((d, i) => (
              <option key={d} value={String(i)}>
                {d}
              </option>
            ))}
          </select>
        </label>
      ) : null}
      <label class="fld">
        <span>At</span>
        {at}
        <input
          class="time9"
          type="time"
          value={at}
          aria-label="The time of day"
          onInput={(e) => {
            set(e.currentTarget.value);
          }}
        />
      </label>
      <label class="fld">
        <span>With</span>
        <select
          value={agent}
          aria-label="Agent"
          onChange={(e) => {
            take(e.currentTarget.value as Schedule["agent"]);
          }}
        >
          {(kinds.length === 0 ? [{ kind: agent }] : kinds).map((k) => (
            <option key={k.kind} value={k.kind}>
              {[names[k.kind], model, effort.toLowerCase()].filter(Boolean).join(", ")}
            </option>
          ))}
        </select>
      </label>
      <div class="shf">
        <span class="fit">It wakes devbox by itself</span>
        <button
          type="button"
          class="btn p"
          disabled={text.trim() === "" || at === ""}
          onClick={() => {
            const words = text.trim();
            backend
              .act({
                do: "schedule",
                schedule: {
                  ...first,
                  agent,
                  title: first.title ?? (words.split(/[.\n]/)[0] ?? words).slice(0, 60),
                  text: words,
                  repeat,
                  at,
                  on: true,
                  ...(repeat === "weekly" ? { day } : {}),
                  ...(model === "" ? {} : { model }),
                  ...(effort === "" ? {} : { effort }),
                },
              })
              .then(
                () => {
                  close();
                  go("/scheduled", phone ? "swap" : "swap");
                },
                () => {
                  toast("It was not scheduled");
                },
              );
          }}
        >
          {first.id === undefined ? "Schedule" : "Save"}
        </button>
      </div>
    </>
  );
}

/** Asks before something that cannot simply be pressed again. */
export function useAsk(): (o: {
  title: string;
  text: string;
  yes: string;
  danger?: boolean;
  go: () => void;
}) => void {
  const { sheet } = useUi();
  return (o) => {
    sheet(
      (close) => (
        <>
          <h3>{o.title}?</h3>
          <p class="sub2">{o.text}</p>
          <div class="two">
            <button type="button" class="btn" onClick={close}>
              Not now
            </button>
            <button
              type="button"
              class={`btn ${o.danger === true ? "dg" : "p"}`}
              onClick={() => {
                close();
                o.go();
              }}
            >
              {o.yes}
            </button>
          </div>
        </>
      ),
      o.title,
      420,
    );
  };
}
