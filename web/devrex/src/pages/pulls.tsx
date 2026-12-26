import type { ComponentChildren, JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import type { Problem, PullAct } from "../backend.ts";
import type { Begin } from "../context.ts";
import { useNow, useUi } from "../context.ts";
import { Mech } from "../mech/Mech.tsx";
import { useFlip, usePresence } from "../motion.ts";
import type { Presence } from "../motion.ts";
import { useLive } from "../store.ts";
import { plural, short } from "../text.ts";
import type { Failure, Past, Pull, PullFile, PullPage, RunPage } from "../types.ts";
import { ICON, Mark } from "../ui/icons.tsx";
import { Block, Choice, Head, Page, ShapeCard } from "../ui/kit.tsx";
import { AsleepPill } from "./artifacts.tsx";
import { Connect } from "./connect.tsx";
import { colour } from "./code.tsx";
import { Results } from "./runs.tsx";
import { useAsk } from "./sheets.tsx";
import { Empty, Select, State, toneOf, usePop } from "./states.tsx";

/** Why a Merge that cannot be pressed cannot be. */
const NOT_YET: Partial<Record<string, string>> = {
  conflicts: "It conflicts with its base",
  failing: "Its CI failed",
  behind: "It is behind its base",
  waiting: "Its CI is running",
  checking: "GitHub is checking",
  standards: "Standards could not finish its CI",
  draft: "It is a draft",
};
const over = (p: Pull): boolean => p.state === "merged" || p.state === "closed";
const back = (p: string): string => `${p} ago`;
export const since = (now: number, t: number): string => {
  const s = short(Math.max(0, now - t));
  if (s === "now") return "just now";
  return s === "1 day" ? "yesterday" : back(s);
};

export function PullTile({ p }: { p: Pull }): JSX.Element {
  const pop = usePop(p.state);
  return (
    <span class={`pt t-${toneOf(p.state)} ${pop}`}>
      {p.state === "merged"
        ? ICON.merge
        : p.state === "closed"
          ? ICON.cross
          : p.bot
            ? ICON.bot
            : ICON.pull}
    </span>
  );
}

/** What can be done to a pull request, with what the user is told of it. */
export function usePullActs(): {
  merge: (p: Pull, anyway?: boolean) => Promise<void>;
  act: (p: Pull, what: PullAct, said?: string) => Promise<boolean>;
} {
  const { backend, toast, roar } = useUi();
  const send = (p: Pull, what: PullAct): Promise<unknown> =>
    backend.act({ do: "pull", repo: p.repo, number: p.number, commit: p.commit, what });
  const no = (e: unknown): void => {
    toast(e instanceof Error ? e.message : "GitHub did not take that", { ms: 2600 });
  };
  return {
    act: (p, what, said) =>
      send(p, what).then(
        () => {
          if (said !== undefined) toast(said, { tick: true, ms: 2000 });
          return true;
        },
        (e: unknown) => {
          no(e);
          return false;
        },
      ),
    merge: async (p, anyway = false) => {
      const asked = send(p, anyway ? "merge-anyway" : "merge");
      const name = `${p.repo} #${String(p.number)}`;
      if (p.bot) {
        await asked.then(() => {
          toast(`Merged ${name}`, { tick: true, ms: 2000 });
        }, no);
        return;
      }
      const took = await roar(name, asked);
      if (!took) await asked.catch(no);
    },
  };
}

/** The key at which GitHub says what a repository's address is, without its owner. */
export const pullPath = (repo: string, n: number): string => `/pulls/${repo}/${String(n)}`;

export function Pulls(): JSX.Element {
  const { backend } = useUi();
  const [tab, turn] = useState<"Open" | "Merged and closed">("Open");
  const [who, whose] = useState("");
  const [repo, pick] = useState("");
  const open = useLive<{ list: Pull[] }>(backend, "pulls");
  const past = useLive<Past>(
    backend,
    tab === "Open"
      ? undefined
      : `pulls?state=past${repo === "" ? "" : `&repo=${encodeURIComponent(repo)}`}`,
    true,
  );
  const { value, bad, again } = open;
  if (bad?.code === "not-connected" || bad?.code === "refused" || bad?.code === "not-dashboard")
    return <Connect why={bad.code} done={again} />;
  if (bad !== undefined && value === undefined)
    return <Failed title="Pull requests" bad={bad} again={again} />;
  const top = (
    <>
      <Head title="Pull requests" right={<AsleepPill />} />
      <div class="it" style={{ marginBottom: "12px" }}>
        <Choice options={["Open", "Merged and closed"]} value={tab} pick={turn} />
      </div>
      <div class="sels it">
        {tab === "Open" ? (
          <Select
            value={who}
            first="Everyone's"
            options={[
              ["people", "People's and agents'"],
              ["bot", "Dependency updates"],
            ]}
            pick={whose}
          />
        ) : (
          <Select
            value={repo}
            first="Every repository"
            options={(past.value?.repos ?? []).map((r) => [r, r])}
            pick={pick}
          />
        )}
      </div>
    </>
  );
  return (
    <Page ready={value !== undefined} shape={<ListShape kind="pulls" />}>
      {top}
      {tab === "Open" ? (
        <Open list={value?.list ?? []} who={who} />
      ) : (
        <Ended past={past.value} old={past.old} repo={repo} />
      )}
    </Page>
  );
}

function Open({ list, who }: { list: Pull[]; who: string }): JSX.Element {
  const box = useRef<HTMLDivElement>(null);
  const mine = list.filter((p) => who === "" || p.bot === (who === "bot"));
  const shown = usePresence(mine, (p) => `${p.repo}${String(p.number)}`, who);
  useFlip(box, shown.map((x) => `${x.item.repo}${String(x.item.number)}${x.is}`).join());
  if (shown.length === 0)
    return who === "bot" ? (
      <Empty title="No dependency update is open">
        {`${String(list.length)} pull ${plural(list.length, "request is", "requests are")} open, but not of that kind.`}
      </Empty>
    ) : (
      <Empty title="No pull request is open">
        One shows here as soon as it is opened in any of your repositories. Once it is merged or
        closed, it is in the other tab.
      </Empty>
    );
  return (
    <div class="card it" ref={box} data-flip="">
      {shown.map((x) => (
        <Row key={`${x.item.repo}${String(x.item.number)}`} p={x.item} is={x.is} />
      ))}
    </div>
  );
}

function Row({ p, is }: { p: Pull; is: Presence }): JSX.Element {
  const { go } = useUi();
  const now = useNow();
  const { merge } = usePullActs();
  const [busy, set] = useState(false);
  const pop = usePop(p.state);
  const id = `${p.repo}${String(p.number)}`;
  return (
    <div class={`prw ${is}`} data-key={id}>
      <PullTile p={p} />
      <button
        type="button"
        class="plain"
        onClick={() => {
          go(pullPath(p.repo, p.number), "push");
        }}
      >
        <b>{p.title}</b>
        <small>
          {p.repo} #{p.number},{" "}
          <span class="nb8">
            {over(p) ? p.state : "opened"}{" "}
            {since(now, over(p) ? (p.ended ?? p.created) : p.created)}
          </span>{" "}
          by {p.bot ? "dependabot" : p.author}
        </small>
        <span class="sts">
          <State is={p.state} />
          {p.review === "due" && !over(p) ? <State is="due" /> : null}
        </span>
      </button>
      {over(p) ? (
        <span />
      ) : (
        <button
          type="button"
          class={`btn ${p.state === "ready" ? "p" : "no"} ${pop}`}
          aria-disabled={p.state !== "ready"}
          title={NOT_YET[p.state]}
          disabled={busy}
          onClick={() => {
            if (p.state !== "ready") {
              go(pullPath(p.repo, p.number), "push");
              return;
            }
            set(true);
            void merge(p).finally(() => {
              set(false);
            });
          }}
        >
          {busy && p.bot ? <span class="spin" /> : "Merge"}
        </button>
      )}
    </div>
  );
}

/** The day something ended, as the list's heading: "Today", "Tuesday 22 December". */
function dayOf(t: number, now: number): string {
  const days = Math.round(
    (new Date(now).setHours(0, 0, 0, 0) - new Date(t).setHours(0, 0, 0, 0)) / 86_400_000,
  );
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  return new Date(t)
    .toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" })
    .replace(",", "");
}
/** Things by the day they happened. */
export function byDay<T>(list: T[], at: (x: T) => number, now: number): [string, T[]][] {
  const out: [string, T[]][] = [];
  for (const x of list) {
    const d = dayOf(at(x), now);
    const last = out.at(-1);
    if (last?.[0] === d) last[1].push(x);
    else out.push([d, [x]]);
  }
  return out;
}

function Ended({
  past,
  old,
  repo,
}: {
  past: Past | undefined;
  old: boolean;
  repo: string;
}): JSX.Element {
  const { backend } = useUi();
  const now = useNow();
  const more = useMore<Pull>(past?.list, past?.left ?? 0, (n) =>
    backend.read<Past>(
      `pulls?state=past&skip=${String(n)}${repo === "" ? "" : `&repo=${encodeURIComponent(repo)}`}`,
    ),
  );
  if (past === undefined) return <ListShape kind="pulls" only />;
  if (more.list.length === 0)
    return (
      <Empty title="None has ended yet">
        A pull request shows here once it is merged or closed.
      </Empty>
    );
  return (
    <div class={old ? "asking" : ""}>
      {byDay(more.list, (p) => p.ended ?? p.created, now).map(([d, l]) => (
        <div key={d}>
          <h2 class="sec dy it">{d}</h2>
          <div class="card it">
            {l.map((p) => (
              <Row key={`${p.repo}${String(p.number)}`} p={p} is="" />
            ))}
          </div>
        </div>
      ))}
      {more.end}
    </div>
  );
}

/** A list that grows by itself as its end comes near. */
export function useMore<T>(
  first: T[] | undefined,
  left: number,
  read: (skip: number) => Promise<{ list: T[]; left: number }>,
): { list: T[]; end: JSX.Element | null } {
  const [more, add] = useState<{ of?: T[]; list: T[]; left: number }>({ list: [], left: 0 });
  const mine = more.of === first ? more : { list: [], left };
  const list = [...(first ?? []), ...mine.list];
  const [busy, set] = useState(false);
  const end = useRef<HTMLButtonElement>(null);
  const next = (): void => {
    if (busy || mine.left === 0) return;
    set(true);
    read(list.length).then(
      (got) => {
        add({
          ...(first === undefined ? {} : { of: first }),
          list: [...mine.list, ...got.list],
          left: got.left,
        });
        set(false);
      },
      () => {
        set(false);
      },
    );
  };
  useEffect(() => {
    if (end.current === null || mine.left === 0) return;
    const see = new IntersectionObserver((x) => {
      if (x.some((i) => i.isIntersecting)) next();
    });
    see.observe(end.current);
    return () => {
      see.disconnect();
    };
  });
  return {
    list,
    end:
      mine.left === 0 ? null : (
        <button type="button" class="more1 plain" ref={end} onClick={next}>
          {busy ? <span class="spin" /> : `Show more: ${mine.left.toLocaleString("en-GB")} left`}
        </button>
      ),
  };
}

export function Failed({
  title,
  bad,
  again,
}: {
  title: string;
  bad: Problem;
  again: () => void;
}): JSX.Element {
  return (
    <Page ready shape={null}>
      <Head title={title} />
      <div class="emp it">
        <Mech clip="fault" />
        <h2>The dashboard did not answer</h2>
        <p>
          {bad.code === "line"
            ? "You are offline."
            : "PRs and runs come from it. DevRex keeps trying, and they come back by themselves."}
        </p>
        <button type="button" class="btn p" onClick={again}>
          Try again
        </button>
      </div>
    </Page>
  );
}

/** The bar of a page that has its title inside; it turns small under the bar as the page scrolls. */
export function Bar({
  to,
  label,
  title,
}: {
  to: string;
  label: string;
  title: string;
}): JSX.Element {
  const { go } = useUi();
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const page = bar.current?.closest(".pg");
    if (page == null) return;
    const look = (): void => {
      page.classList.toggle("scrolled", page.scrollTop > 50);
    };
    page.addEventListener("scroll", look, { passive: true });
    return () => {
      page.removeEventListener("scroll", look);
    };
  }, []);
  return (
    <div class="nb detailh pin it" ref={bar}>
      <div class="row1">
        <button
          type="button"
          class="bk"
          onClick={() => {
            go(to, "pop");
          }}
        >
          {ICON.back}
          {label}
        </button>
        <span class="ttl">{title}</span>
        <span />
      </div>
    </div>
  );
}

const TABS = ["talk", "ci", "files"] as const;
type Tab = (typeof TABS)[number];

/** One pull request: how it stands, what was said, its CI and its changes. */
export function PullOne({
  repo,
  n,
  first = "talk",
}: {
  repo: string;
  n: number;
  first?: Tab;
}): JSX.Element {
  const { backend, begin } = useUi();
  const now = useNow();
  const path = `pulls/${repo}/${String(n)}`;
  const { value: p, bad, again } = useLive<PullPage>(backend, path);
  const [tab, turn] = useState<Tab>(first);
  const [side, slide] = useState("");
  const { act, merge } = usePullActs();
  const ask = useAsk();
  const [busy, set] = useState<string>();
  const [drop, dropped] = useState(false);
  const from = useRef<{ x: number; y: number }>(undefined);
  if (bad?.code === "gone")
    return (
      <Missing
        to="/pulls"
        label="PRs"
        title="That pull request is not here"
        all="See all pull requests"
      >
        Its repository was deleted, or it never was.
      </Missing>
    );
  if (bad !== undefined && p === undefined)
    return <Failed title="Pull request" bad={bad} again={again} />;
  if (p === undefined) return <Page ready={false} shape={<PageShape kind="pull" />} />;
  const go = (to: Tab): void => {
    if (to === tab) return;
    slide(TABS.indexOf(to) > TABS.indexOf(tab) ? "fromr" : "froml");
    turn(to);
  };
  const doing = (what: string, f: Promise<unknown>): void => {
    set(what);
    void f.finally(() => {
      set(undefined);
    });
  };
  const button = (
    what: PullAct,
    name: string,
    ing: string,
    press: () => void,
    kind = "",
  ): JSX.Element => (
    <button
      type="button"
      key={what}
      class={`btn ${kind}`}
      disabled={busy !== undefined}
      onClick={press}
    >
      {busy === what ? (
        <>
          <span class="spin" />
          {ing}
        </>
      ) : (
        name
      )}
    </button>
  );
  const start: NonNullable<Begin["from"]> = {
    title: `${repo} #${String(n)}`,
    chips: [`${repo} #${String(n)}`, p.branch],
    repo,
    branch: p.branch,
    note: p.title,
  };
  const acts: JSX.Element[] = [];
  if (over(p)) {
    if (!drop)
      acts.push(
        button(
          "drop-branch",
          "Delete branch",
          "Deleting…",
          () => {
            ask({
              title: "Delete branch",
              text: `${p.branch} is deleted on GitHub.`,
              yes: "Delete branch",
              danger: true,
              go: () => {
                doing(
                  "drop-branch",
                  act(p, "drop-branch", "The branch is deleted").then((ok) => {
                    dropped(ok);
                  }),
                );
              },
            });
          },
          "dg",
        ),
      );
  } else {
    if (p.state === "failing" || p.state === "standards")
      acts.push(
        button("again", "Run failed jobs again", "Asking…", () => {
          doing("again", act(p, "again", "The failed jobs run again"));
        }),
      );
    if (p.state === "behind")
      acts.push(
        button("update", "Update branch", "Updating…", () => {
          doing("update", act(p, "update", "Its branch has the newest base"));
        }),
      );
    acts.push(
      button(
        "close",
        "Close",
        "Closing…",
        () => {
          ask({
            title: "Close",
            text: "It can be reopened for as long as its branch is there.",
            yes: "Close",
            danger: true,
            go: () => {
              doing("close", act(p, "close", "Closed"));
            },
          });
        },
        "dg",
      ),
    );
  }
  const main =
    p.state === "merged" ? (
      button("revert", "Revert", "Reverting…", () => {
        ask({
          title: "Revert",
          text: "This opens a pull request that undoes the change. Nothing changes until that one is merged.",
          yes: "Revert",
          go: () => {
            doing("revert", act(p, "revert", "A pull request that takes it back is open"));
          },
        });
      })
    ) : p.state === "closed" ? (
      button(
        "reopen",
        "Reopen",
        "Reopening…",
        () => {
          doing("reopen", act(p, "reopen", "Reopened"));
        },
        "p",
      )
    ) : p.state === "standards" ? (
      button(
        "merge-anyway",
        "Merge anyway",
        "Merging…",
        () => {
          ask({
            title: "Merge anyway",
            text: "Nothing of this change failed, but not everything was checked, because standards or GitHub could not finish. The merge is written into the log.",
            yes: "Merge anyway",
            go: () => {
              doing("merge-anyway", merge(p, true));
            },
          });
        },
        "p",
      )
    ) : p.state === "ready" ? (
      button(
        "merge",
        "Merge",
        "Merging…",
        () => {
          doing("merge", merge(p));
        },
        "p",
      )
    ) : (
      <button type="button" class="btn no" disabled style={{ fontSize: "14px" }}>
        {NOT_YET[p.state] ?? "It cannot be merged yet"}
      </button>
    );
  return (
    <Page ready shape={null} fixed={false}>
      <Bar to="/pulls" label="PRs" title={p.title} />
      <div class="bdy">
        <h1 class="pgt it">{p.title}</h1>
        <p class="pgs it">
          <a class="lk1" href={p.html} target="_blank" rel="noreferrer">
            {repo} #{n}
          </a>{" "}
          by {p.bot ? "dependabot" : p.author}, from <code>{p.branch}</code>,{" "}
          <span class="nb8">
            {over(p) ? p.state : "opened"}{" "}
            {since(now, over(p) ? (p.ended ?? p.created) : p.created)}
          </span>
        </p>
        <Deck state={p.state}>
          <div class="sts">
            <State is={over(p) ? p.state : "open"} />
            {over(p) ? null : (
              <>
                <State is={p.state} />
                <State is={p.review ?? "none"} />
              </>
            )}
          </div>
          {acts.length === 0 ? null : <div class="acts">{acts}</div>}
        </Deck>
        <div class="ptabs it">
          <Choice<Tab>
            options={[
              { value: "talk", label: "Conversation" },
              {
                value: "ci",
                label: `CI${p.failures === undefined || p.failures === 0 || over(p) ? "" : `, ${String(p.failures)} failed`}`,
              },
              { value: "files", label: `${String(p.files)} ${plural(p.files, "file")}` },
            ]}
            value={tab}
            pick={go}
          />
        </div>
        <div
          class={`tabb ${side}`}
          key={tab}
          onTouchStart={(e) => {
            const t = e.touches[0];
            from.current = t === undefined ? undefined : { x: t.clientX, y: t.clientY };
          }}
          onTouchEnd={(e) => {
            const t = e.changedTouches[0];
            const a = from.current;
            if (t === undefined || a === undefined) return;
            const dx = t.clientX - a.x;
            if (Math.abs(dx) < 60 || Math.abs(dx) < 2 * Math.abs(t.clientY - a.y)) return;
            const to = TABS[TABS.indexOf(tab) + (dx < 0 ? 1 : -1)];
            if (to !== undefined) go(to);
          }}
        >
          {tab === "talk" ? (
            <Talk p={p} />
          ) : tab === "ci" ? (
            <Ci p={p} start={start} />
          ) : (
            <Files p={p} />
          )}
        </div>
      </div>
      <div class="abar">
        <button
          type="button"
          class="btn"
          onClick={() => {
            begin({ from: start });
          }}
        >
          {ICON.sessions}Ask an agent
        </button>
        {main}
      </div>
    </Page>
  );
}

export function Deck({
  state,
  children,
}: {
  state: string;
  children: ComponentChildren;
}): JSX.Element {
  const { deck } = useNope();
  const pop = usePop(state);
  return <div class={`card deck it ${pop} ${deck}`}>{children}</div>;
}

/** The deck shakes its head when the server said no to what was already shown. */
const nope = new Set<() => void>();
export const sayNope = (): void => {
  for (const f of nope) f();
};
function useNope(): { deck: string } {
  const [no, set] = useState(false);
  useEffect(() => {
    const f = (): void => {
      set(true);
      setTimeout(() => {
        set(false);
      }, 700);
    };
    nope.add(f);
    return () => {
      nope.delete(f);
    };
  }, []);
  return { deck: no ? "nah" : "" };
}

/** Text of GitHub's, which the dashboard cleans before it gives it out; links to pull requests stay in the app. */
const Html = ({ html }: { html: string }): JSX.Element => (
  <div class="html8" dangerouslySetInnerHTML={{ __html: html }} />
);

function Talk({ p }: { p: PullPage }): JSX.Element {
  const now = useNow();
  return (
    <>
      <h2 class="sec it" style={{ marginTop: "4px" }}>
        Description
      </h2>
      <div class="card prose it">
        {p.body === "" ? (
          <p style={{ color: "var(--qt)" }}>Whoever opened it wrote no description.</p>
        ) : (
          <Html html={p.body} />
        )}
      </div>
      <h2 class="sec it">
        Comments {p.notes.length === 0 ? null : <small>{p.notes.length}</small>}
      </h2>
      {p.notes.length === 0 ? (
        <Empty title="Nobody has said anything yet">
          Comments, reviews and what standards reports about its CI show here.
        </Empty>
      ) : (
        <div class="card it">
          {p.notes.map((c) => (
            <div class="sd" key={c.id}>
              <header>
                {c.by === "standards" ? (
                  <span class="wh">{ICON.standards}</span>
                ) : c.verdict === undefined ? (
                  <span class="wh">{c.by.charAt(0).toUpperCase()}</span>
                ) : (
                  <span class="av s cc rv8">
                    <Mark body="currentColor" eyes="var(--pch)" />
                  </span>
                )}
                <b>{c.verdict === undefined ? c.by : "The agent's review"}</b>
                {c.verdict === undefined ? null : (
                  <span>{c.verdict === "approved" ? "approved" : "asked for changes"}</span>
                )}
                {c.at_ === undefined ? null : <code>{c.at_}</code>}
                <span>{since(now, c.at)}</span>
              </header>
              <Html html={c.html} />
            </div>
          ))}
        </div>
      )}
    </>
  );
}

function Ci({ p, start }: { p: PullPage; start: NonNullable<Begin["from"]> }): JSX.Element {
  const { backend } = useUi();
  const { value, bad, again } = useLive<RunPage>(
    backend,
    p.run === undefined ? undefined : `runs/${p.repo}/${String(p.run)}`,
  );
  if (p.run === undefined)
    return over(p) ? (
      <Empty title="No run is known for its last commit">
        It was merged or closed before the dashboard was there to see one, or the run is older than
        what is kept. GitHub may still have it.
      </Empty>
    ) : (
      <Empty title="Its CI has not begun">
        GitHub starts a run for the last commit within a minute, and it shows here by itself. None
        comes while the branch conflicts with its base.
      </Empty>
    );
  if (bad !== undefined && value === undefined)
    return <PartFailed what="the CI" bad={bad} again={again} />;
  if (value === undefined) return <RunShape />;
  return <Results run={value} draw start={(f) => ({ ...start, ...failure(f, start) })} />;
}

/** What goes along to an agent with a failure. */
export const failure = (
  f: Failure[],
  of: NonNullable<Begin["from"]>,
): NonNullable<Begin["from"]> => ({
  ...of,
  title: `${of.title}, ${f.length === 1 ? "1 failure" : `${String(f.length)} failures`}`,
  bad: f.length === 1 ? "1 failure" : `${String(f.length)} failures`,
  note: f.map((x) => `${x.name}\n${x.command}`).join("\n"),
});

const PartFailed = ({
  what,
  bad,
  again,
}: {
  what: string;
  bad: Problem;
  again: () => void;
}): JSX.Element => (
  <div class="card it nothing in8">
    <b>GitHub did not give {what}</b>
    <p>
      {bad.code === "slow" ? "It took longer than 20 seconds." : bad.text} Everything else of this
      pull request is here.
    </p>
    <button type="button" class="btn" onClick={again}>
      Try again
    </button>
  </div>
);

function Files({ p }: { p: PullPage }): JSX.Element {
  const { backend } = useUi();
  const { value, bad, again } = useLive<PullFile[]>(
    backend,
    `pulls/${p.repo}/${String(p.number)}/files`,
  );
  const [shut, fold] = useState<string[]>([]);
  const [plain, set] = useState(true);
  useEffect(() => {
    if (value === undefined) return;
    // The words come first, and their colours a moment later.
    const id = setTimeout(() => {
      set(false);
    }, 60);
    return () => {
      clearTimeout(id);
    };
  }, [value === undefined]);
  if (bad !== undefined && value === undefined)
    return <PartFailed what="the changes" bad={bad} again={again} />;
  if (value === undefined)
    return (
      <div class="loading">
        {[5, 3].map((k) => (
          <div
            class="card"
            key={k}
            style={{
              marginBottom: "10px",
              padding: "16px 16px 18px",
              display: "grid",
              gap: "12px",
            }}
          >
            <Block w="46%" h={12} />
            {["82%", "64%", "74%", "90%", "40%"].slice(0, k).map((w) => (
              <Block key={w} w={w} h={9} />
            ))}
          </div>
        ))}
      </div>
    );
  if (value.length === 0)
    return (
      <Empty title="It changes nothing">
        Its branch and its base are the same, commit for commit.
      </Empty>
    );
  return (
    <>
      {value.map((f) => {
        const closed = shut.includes(f.path);
        return (
          <div class="card it" key={f.path} style={{ marginBottom: "10px" }}>
            <button
              type="button"
              class={`fileh plain ${closed ? "shut" : ""}`}
              aria-expanded={!closed}
              onClick={() => {
                fold(closed ? shut.filter((x) => x !== f.path) : [...shut, f.path]);
              }}
            >
              {ICON.forward}
              <span>{f.path}</span>
              {f.added === 0 ? null : <em class="pls">+{f.added}</em>}
              {f.removed === 0 ? null : <em class="mns">−{f.removed}</em>}
            </button>
            {f.lines.length === 0 ? (
              <p class="filen">
                GitHub shows no difference here: the file is binary, very large, or was only moved.
              </p>
            ) : (
              <div class={`fold8 ${closed ? "" : "on"}`}>
                <div>
                  <div class={`dff ${plain ? "plain" : ""}`}>
                    {f.lines.map(([op, old, line, text], i) =>
                      op === "@" ? (
                        <div class="dl8 hk" key={i}>
                          <span />
                          <span />
                          <span />
                          <span>{text}</span>
                        </div>
                      ) : (
                        <div class={`dl8 ${op === "+" ? "add" : op === "-" ? "del" : ""}`} key={i}>
                          <span>{old}</span>
                          <span>{line}</span>
                          <span>{op === "-" ? "−" : op}</span>
                          <span>{colour(text)}</span>
                        </div>
                      ),
                    )}
                  </div>
                </div>
              </div>
            )}
          </div>
        );
      })}
    </>
  );
}

export const Missing = ({
  to,
  label,
  title,
  all,
  children,
}: {
  to: string;
  label: string;
  title: string;
  all: string;
  children: string;
}): JSX.Element => {
  const { go } = useUi();
  return (
    <Page ready shape={null}>
      <Bar to={to} label={label} title="" />
      <div class="emp it">
        <Mech clip="watch" />
        <h2>{title}</h2>
        <p>{children}</p>
        <button
          type="button"
          class="btn p"
          onClick={() => {
            go(to, "pop");
          }}
        >
          {all}
        </button>
      </div>
    </Page>
  );
};

// The shapes of these pages.
const RowShape = ({ button }: { button: boolean }): JSX.Element => (
  <div class="prw">
    <span class="sk" style={{ width: "34px", height: "34px", borderRadius: "11px" }} />
    <span style={{ display: "grid", gap: "9px" }}>
      <Block w="82%" h={14} />
      <Block w="62%" h={11} />
      <Block w="38%" h={11} />
    </span>
    {button ? <Block w={70} h={34} style={{ borderRadius: "17px", alignSelf: "center" }} /> : null}
  </div>
);
export const ListShape = ({
  kind,
  only = false,
}: {
  kind: "pulls" | "runs";
  only?: boolean;
}): JSX.Element => {
  const rows = (
    <ShapeCard i={0} style={{ padding: 0 }}>
      {[0, 1, 2, 3, 4, 5].slice(0, kind === "pulls" ? 6 : 5).map((i) => (
        <RowShape key={i} button={kind === "pulls"} />
      ))}
    </ShapeCard>
  );
  if (only) return <div class="loading">{rows}</div>;
  return (
    <>
      <div class="skh">
        <Block w={190} h={30} style={{ borderRadius: "10px" }} />
      </div>
      {kind === "pulls" ? (
        <>
          <Block w={250} h={38} style={{ borderRadius: "19px", marginBottom: "12px" }} />
          <Block w={130} h={36} style={{ borderRadius: "18px", marginBottom: "12px" }} />
        </>
      ) : (
        <>
          <div style={{ display: "flex", gap: "8px", marginBottom: "22px" }}>
            <Block w={158} h={36} style={{ borderRadius: "18px" }} />
            <Block w={118} h={36} style={{ borderRadius: "18px" }} />
          </div>
          <Block w={60} h={14} style={{ marginBottom: "12px" }} />
        </>
      )}
      {rows}
    </>
  );
};

const LanesShape = ({ i }: { i: number }): JSX.Element => (
  <ShapeCard i={i}>
    <div style={{ display: "grid", gap: "12px" }}>
      {(
        [
          [0, 22],
          [18, 40],
          [20, 58],
          [24, 74],
          [90, 10],
        ] as const
      ).map(([a, b]) => (
        <span key={a} style={{ display: "grid", gridTemplateColumns: "54px 1fr", gap: "12px" }}>
          <Block w="80%" h={10} />
          <Block w={`${String(b)}%`} style={{ marginLeft: `${String(a)}%` }} />
        </span>
      ))}
    </div>
  </ShapeCard>
);
const RunShape = (): JSX.Element => (
  <div class="loading">
    <LanesShape i={0} />
  </div>
);
export const PageShape = ({ kind }: { kind: "pull" | "run" }): JSX.Element => (
  <>
    <div class="skh" style={{ paddingBottom: "18px" }}>
      <Block w={70} h={18} />
    </div>
    <Block w="88%" h={24} style={{ borderRadius: "8px", marginBottom: "9px" }} />
    <Block w="64%" style={{ marginBottom: "18px" }} />
    <ShapeCard i={0}>
      <div style={{ display: "grid", gap: "14px" }}>
        <Block w="70%" h={13} />
        <Block w="56%" h={36} style={{ borderRadius: "18px" }} />
      </div>
    </ShapeCard>
    {kind === "run" ? (
      <>
        <div style={{ height: "12px" }} />
        <LanesShape i={1} />
        <Block w={90} h={14} style={{ margin: "24px 0 12px" }} />
        <ShapeCard i={2} style={{ padding: 0 }}>
          <RowShape button={false} />
          <RowShape button={false} />
          <RowShape button={false} />
        </ShapeCard>
      </>
    ) : (
      <>
        <Block w="100%" h={40} style={{ borderRadius: "20px", margin: "16px 0 18px" }} />
        <Block w={100} h={14} style={{ marginBottom: "12px" }} />
        <ShapeCard i={1}>
          <div style={{ display: "grid", gap: "13px" }}>
            {["96%", "88%", "92%", "40%"].map((w) => (
              <Block key={w} w={w} />
            ))}
            <Block w="100%" h={70} style={{ borderRadius: "14px" }} />
            <Block w="70%" />
          </div>
        </ShapeCard>
        <Block w={90} h={14} style={{ margin: "22px 0 12px" }} />
        <ShapeCard i={2}>
          <div style={{ display: "grid", gap: "13px" }}>
            {["44%", "94%", "60%"].map((w) => (
              <Block key={w} w={w} />
            ))}
          </div>
        </ShapeCard>
      </>
    )}
  </>
);
