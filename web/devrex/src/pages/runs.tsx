import type { JSX } from "preact";
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import type { Problem, RunAct } from "../backend.ts";
import type { Begin } from "../context.ts";
import { useNow, useUi } from "../context.ts";
import { useFlip, usePresence } from "../motion.ts";
import type { Presence } from "../motion.ts";
import { useLive } from "../store.ts";
import { plural, span } from "../text.ts";
import type { Failure, Job, Run, RunPage, RunState, Runs as RunList, TestLine } from "../types.ts";
import { ICON, Tick } from "../ui/icons.tsx";
import { Block, Head, Page } from "../ui/kit.tsx";
import { AsleepPill } from "./artifacts.tsx";
import { Connect } from "./connect.tsx";
import {
  Bar,
  Deck,
  Failed,
  ListShape,
  Missing,
  PageShape,
  byDay,
  failure,
  pullPath,
  sayNope,
  since,
  useMore,
} from "./pulls.tsx";
import { useAsk } from "./sheets.tsx";
import { Empty, Select, State, nameOf, toneOf, usePop } from "./states.tsx";

const goes = (s: RunState): boolean =>
  s === "running" || s === "queued" || s === "held" || s === "stopping";

/** How long, as a run says it: "38 s", "5 min", "1 h 4 min". */
const long = (ms: number): string => {
  const s = Math.max(1, Math.round(ms / 1000));
  return s < 60
    ? `${String(s)} s`
    : span(Math.max(60_000, Math.round(ms / 60_000) * 60_000)).replace(/ 0 min$/, "");
};
const checks = (n: number): string => `${n.toLocaleString("en-GB")} ${plural(n, "check")}`;

function RunTile({ r }: { r: Run }): JSX.Element {
  const pop = usePop(r.state);
  return (
    <span class={`pt t-${toneOf(r.state)} ${pop}`}>
      {r.state === "failed" ? ICON.cross : r.state === "passed" ? ICON.tick : ICON.runs}
    </span>
  );
}

const STATES: [string, string][] = ["failed", "standards", "passed", "running", "cancelled"].map(
  (s) => [s, nameOf(s)],
);

export function Runs(): JSX.Element {
  const { backend } = useUi();
  const now = useNow();
  const [repo, pick] = useState("");
  const [state, choose] = useState("");
  const query = [
    repo === "" ? "" : `repo=${encodeURIComponent(repo)}`,
    state === "" ? "" : `state=${state}`,
  ]
    .filter(Boolean)
    .join("&");
  const path = `runs${query === "" ? "" : `?${query}`}`;
  const { value, bad, old, again } = useLive<RunList>(backend, path, true);
  const more = useMore<Run>(value?.list, value?.left ?? 0, (n) =>
    backend.read<RunList>(`runs?skip=${String(n)}${query === "" ? "" : `&${query}`}`),
  );
  const box = useRef<HTMLDivElement>(null);
  const shown = usePresence(
    more.list,
    (r) => String(r.id),
    path + String(old) + String(more.list.length > 60),
  );
  useFlip(box, shown.map((x) => String(x.item.id) + x.is).join());
  if (bad?.code === "not-connected" || bad?.code === "refused" || bad?.code === "not-dashboard")
    return <Connect why={bad.code} done={again} />;
  if (bad !== undefined && value === undefined)
    return <Failed title="Runs" bad={bad} again={again} />;
  const days = byDay(shown, (x) => x.item.began, now);
  return (
    <Page ready={value !== undefined} shape={<ListShape kind="runs" />}>
      <Head title="Runs" right={<AsleepPill />} />
      <div class="sels it">
        <Select
          value={repo}
          first="Every repository"
          options={(value?.repos ?? []).map((r) => [r, r])}
          pick={pick}
        />
        <Select value={state} first="Any result" options={STATES} pick={choose} />
      </div>
      {shown.length === 0 ? (
        query === "" ? (
          <Empty title="No run has been seen yet">
            Every CI run of your repositories shows here, from the first push or pull request on.
          </Empty>
        ) : (
          <Empty title="No run is like that">
            {`None of the last runs${repo === "" ? "" : ` of ${repo}`} is that. Choose another repository or result above.`}
          </Empty>
        )
      ) : (
        <div class={old ? "asking" : ""} ref={box} data-flip="">
          {days.map(([d, l]) => (
            <div key={d}>
              <h2 class="sec dy it">{d}</h2>
              <div class="card it">
                {l.map((x) => (
                  <Row key={x.item.id} r={x.item} is={x.is} />
                ))}
              </div>
            </div>
          ))}
          {more.end}
        </div>
      )}
    </Page>
  );
}

function Row({ r, is }: { r: Run; is: Presence }): JSX.Element {
  const { go } = useUi();
  const now = useNow(goes(r.state) ? 1000 : 10_000);
  const begun =
    r.state === "queued"
      ? `Asked for ${since(now, r.began)}, not started yet`
      : [
          `Started ${since(now, r.began)}`,
          r.ended === undefined
            ? `running for ${long(now - r.began)}`
            : `ran for ${long(r.ended - r.began)}`,
          ...(r.checks === undefined || r.ended === undefined ? [] : [`with ${checks(r.checks)}`]),
        ].join(", ");
  return (
    <button
      type="button"
      class={`prw plain ${is}`}
      data-key={String(r.id)}
      onClick={() => {
        go(`/runs/${r.repo}/${String(r.id)}`, "push");
      }}
    >
      <RunTile r={r} />
      <span>
        <b>{r.title}</b>
        <small>
          {r.repo} · {r.kind}
        </small>
        <small>{begun}</small>
        <span class="sts">
          <State
            is={r.state}
            text={
              r.state === "failed" && r.failures !== undefined
                ? `${String(r.failures)} failed`
                : undefined
            }
          />
        </span>
      </span>
      <span />
    </button>
  );
}

const WHY = {
  queued: {
    title: "It has not started yet",
    text: "It is waiting for GitHub to give it a machine, which usually takes less than a minute. Its suites show here as soon as it has one.",
  },
  planned: {
    title: "It is being planned",
    text: "Standards looks at what changed and works out which suites have to run. They show here in a moment.",
  },
  never: {
    title: "It was stopped before anything ran",
    text: "So there are no suites and no results, and nothing failed. Somebody cancelled it, or a newer run of the same branch took its place.",
  },
} as const;

/** One run: its jobs over the time they took, then what failed, then every suite. */
export function RunOne({ repo, id }: { repo: string; id: number }): JSX.Element {
  const { backend, begin, toast, go } = useUi();
  const now = useNow();
  const { value, bad, again } = useLive<RunPage>(backend, `runs/${repo}/${String(id)}`);
  // What was pressed shows at once, and is put right when GitHub says no.
  const [asked, set] = useState<{ state: RunState; of: RunPage }>();
  const ask = useAsk();
  if (bad?.code === "gone")
    return (
      <Missing to="/runs" label="Runs" title="That run is not here" all="See all runs">
        It was deleted on GitHub, or is older than the 90 days that are kept.
      </Missing>
    );
  if (bad !== undefined && value === undefined)
    return <Failed title="Run" bad={bad} again={again} />;
  if (value === undefined) return <Page ready={false} shape={<PageShape kind="run" />} />;
  const now_ = asked?.of === value ? asked.state : undefined;
  const r: RunPage =
    now_ === undefined
      ? value
      : now_ === "queued"
        ? { ...value, state: now_, jobs: [], failed: [], flakes: [], broken: [] }
        : { ...value, state: now_ };
  const live = goes(r.state);
  const act = (what: RunAct, state: RunState, said?: string): void => {
    set({ state, of: value });
    backend.act({ do: "run", repo, id, what }).then(
      () => {
        if (said !== undefined) toast(said, { tick: true, ms: 1800 });
      },
      (e: unknown) => {
        set(undefined);
        sayNope();
        toast(e instanceof Error ? e.message : "GitHub did not take that", { ms: 2600 });
      },
    );
  };
  const start: NonNullable<Begin["from"]> = {
    title: r.pull === undefined ? `${repo}, ${r.title}` : `${repo} #${String(r.pull)}`,
    chips: [r.pull === undefined ? repo : `${repo} #${String(r.pull)}`, r.branch],
    repo,
    branch: r.branch,
    note: r.title,
  };
  const empty = r.jobs.length === 0;
  const all = (
    <button
      type="button"
      class="btn"
      onClick={() => {
        act("again-all", "queued", "Everything runs again");
      }}
    >
      Run everything again
    </button>
  );
  const pull = r.pull;
  return (
    <Page ready shape={null}>
      <Bar to="/runs" label="Runs" title={r.title} />
      <div class="bdy">
        <h1 class="pgt it">{r.title}</h1>
        <p class="pgs it">
          {repo},{" "}
          {pull === undefined ? (
            r.kind.toLowerCase()
          ) : (
            <>
              pull request for{" "}
              <button
                type="button"
                class="lk1 plain"
                onClick={() => {
                  go(pullPath(repo, pull), "push");
                }}
              >
                #{pull}
              </button>
            </>
          )}{" "}
          at <code>{r.commit.slice(0, 7)}</code>, <span class="nb8">{since(now, r.began)}</span>
          {(r.attempt ?? 1) > 1 ? (
            <>
              , <span class="nb8">attempt {r.attempt}</span>
            </>
          ) : null}
        </p>
        <Deck state={r.state}>
          <div class="sts">
            <State is={r.state} />
            {live || empty ? null : (
              <span class="mins8">
                {long((r.ended ?? now) - r.began)}
                {r.minutes === undefined
                  ? ""
                  : `, ${String(r.minutes)} runner ${plural(r.minutes, "minute")}`}
                {(r.attempt ?? 1) > 1 ? " with the attempts before" : ""}
              </span>
            )}
          </div>
          {live || r.state === "passed" || empty ? null : <div class="acts">{all}</div>}
        </Deck>
        <div style={{ height: "12px" }} />
        <Results run={r} draw={!live} start={(f) => ({ ...start, ...failure(f, start) })} />
      </div>
      {live ? (
        <div class="abar one">
          {r.state === "stopping" ? (
            <button type="button" class="btn no" disabled>
              It is being cancelled
            </button>
          ) : (
            <button
              type="button"
              class="btn dg"
              onClick={() => {
                ask({
                  title: "Cancel run",
                  text: "Its jobs stop where they are. It can be run again.",
                  yes: "Cancel run",
                  danger: true,
                  go: () => {
                    act("cancel", "stopping");
                  },
                });
              }}
            >
              Cancel run
            </button>
          )}
        </div>
      ) : r.state === "passed" || empty ? (
        <div class="abar one">{all}</div>
      ) : (
        <div class="abar">
          <button
            type="button"
            class="btn"
            onClick={() => {
              begin({ from: r.failed.length === 0 ? start : failure(r.failed, start) });
            }}
          >
            {ICON.sessions}Ask an agent
          </button>
          <button
            type="button"
            class="btn p"
            onClick={() => {
              act("again", "queued", "The failed jobs run again");
            }}
          >
            Run failed jobs again
          </button>
        </div>
      )}
    </Page>
  );
}

/** What a run did: the same on its own page and on its pull request's. */
export function Results({
  run: r,
  draw,
  start,
}: {
  run: RunPage;
  draw: boolean;
  start: (f: Failure[]) => NonNullable<Begin["from"]>;
}): JSX.Element {
  const { begin, go } = useUi();
  if (r.jobs.length === 0) {
    const { behind } = r;
    if (r.state === "held")
      return (
        <Empty title="It waits for the run before it">
          <>
            Runs of the same branch go one after the other, so that each finds things as the one
            before left them. It starts by itself once{" "}
            {behind === undefined ? (
              "that one"
            ) : (
              <button
                type="button"
                class="lk1 plain"
                onClick={() => {
                  go(`/runs/${r.repo}/${String(behind.id)}`, "push");
                }}
              >
                {behind.title}
              </button>
            )}{" "}
            has ended. If a newer one comes meanwhile, that one takes its place.
          </>
        </Empty>
      );
    const why =
      r.why ??
      (r.state === "queued"
        ? "queued"
        : r.state === "running"
          ? "planned"
          : r.state === "cancelled"
            ? "never"
            : "nothing");
    if (why === "nothing")
      return (
        <Empty title="It ended without running anything">
          GitHub did not start a single job of it. That is mostly a mistake in the workflow file, or
          a limit of the account. GitHub's page of it says which.
        </Empty>
      );
    return <Empty title={WHY[why].title}>{WHY[why].text}</Empty>;
  }
  const n = r.all ?? r.failed.length;
  const failedJobs = r.jobs.filter((j) => j.state === "failed");
  const soFar =
    goes(r.state) && r.failed.length === 0
      ? r.jobs.flatMap((j) =>
          (j.last ?? []).filter((t) => t.verdict === "failed").map((t) => ({ t, j })),
        )
      : [];
  return (
    <>
      <Lanes run={r} draw={draw} />
      {r.state === "failed" && n === 0 && failedJobs.length > 0 ? (
        <>
          <div style={{ height: "12px" }} />
          <Empty title="It failed, and no test is named for it">
            {failedJobs.some((j) => j.tests === undefined && j.checks === undefined)
              ? "What its suites found has not been read yet, or they never got to write it down. Open the job below that is marked Failed."
              : "Something around the tests failed. Open the job below that is marked Failed: the end of its log says what."}
          </Empty>
        </>
      ) : null}
      {soFar.length === 0 ? null : (
        <Grown>
          <h2 class="sec">
            {soFar.length === 1
              ? "One test has failed so far"
              : `${String(soFar.length)} tests have failed so far`}
          </h2>
          <div class="card">
            {soFar.map(({ t, j }) => (
              <div class="prw new" key={t.name}>
                <span class="pt t-r">{ICON.cross}</span>
                <div>
                  <b>{t.name}</b>
                  <small>
                    {j.name}, {t.seconds.toFixed(1)} s
                  </small>
                </div>
                <State is="failed" />
              </div>
            ))}
          </div>
          <p class="once8">It runs once more by itself before it counts.</p>
        </Grown>
      )}
      {r.failed.length === 0 ? null : (
        <Grown quiet={!goes(r.state)}>
          <h2 class="sec it">
            {n === 1 ? "One failure" : `${String(n)} failures`}
            {n < 3 ? null : (
              <button
                type="button"
                class="act1 plain"
                onClick={() => {
                  begin({ from: start(r.failed) });
                }}
              >
                Send all to an agent
              </button>
            )}
          </h2>
          <div class="card it">
            {r.failed.map((f) => (
              <Fail key={f.name} f={f} start={start} hot={goes(r.state)} />
            ))}
          </div>
        </Grown>
      )}
      {r.broken.length === 0 ? null : (
        <>
          <h2 class="sec it">Not this repository's to fix</h2>
          <div class="card it">
            {r.broken.map((b) => (
              <div class="fcard" key={b.name}>
                <b>{b.name}</b>
                <pre class="cde">{b.output}</pre>
              </div>
            ))}
          </div>
        </>
      )}
      {r.flakes.length === 0 ? null : (
        <>
          <h2 class="sec it">Failed once, then passed by itself</h2>
          <div class="card it">
            {r.flakes.map((f) => (
              <Fail key={f.name} f={f} start={start} />
            ))}
          </div>
        </>
      )}
      <h2 class="sec it">Suites</h2>
      <div class="card it">
        {r.jobs.map((j) => (
          <Suite key={j.id} j={j} r={r} />
        ))}
      </div>
    </>
  );
}

/** Opens its height when it comes while the page is looked at. */
function Grown({
  children,
  quiet = false,
}: {
  children: JSX.Element | JSX.Element[];
  quiet?: boolean;
}): JSX.Element {
  return <div class={quiet ? "" : "grown8"}>{quiet ? children : <div>{children}</div>}</div>;
}

const NICE = [0.25, 0.5, 1, 2, 4, 10, 20, 30, 60];
const MIN = 60_000;

/** The jobs over the run's time: a thin rail while one waits for its machine, a bar while it runs. */
function Lanes({ run: r, draw }: { run: RunPage; draw: boolean }): JSX.Element {
  const live = r.ended === undefined;
  const clock = useNow(live ? 100 : 60_000);
  const { total, at } = useMemo(() => {
    const end = r.ended ?? Math.max(clock, ...r.jobs.map((j) => j.ended ?? 0));
    const length = Math.max(MIN, end - r.began);
    return {
      total: length,
      at: (t: number): number => Math.min(100, Math.max(0, ((t - r.began) / length) * 100)),
    };
  }, [r, live ? clock : 0]);
  const step = (NICE.find((n) => total / MIN / n <= 4.5) ?? 120) * MIN;
  const pc = (n: number): string => `${n.toFixed(2)}%`;
  return (
    <div class={`card ln8 it ${r.jobs.length > 8 ? "thin" : ""} ${draw ? "draw" : ""}`}>
      {r.jobs.map((j, i) => {
        const from = j.started ?? (live ? clock : (j.ended ?? r.ended ?? clock));
        const to = j.ended ?? (live ? clock : (r.ended ?? clock));
        return (
          <div class="lr" key={j.id} style={j.queued > clock && live ? { opacity: 0.35 } : {}}>
            <span>{j.name}</span>
            <span class="lt" style={{ "--i": String(i) }}>
              <u style={{ left: pc(at(j.queued)), width: pc(at(from) - at(j.queued)) }} />
              {j.started === undefined ? null : (
                <i
                  class={j.ended === undefined && live ? "go" : `t-${toneOf(j.state)}`}
                  style={{ "--i": String(i), left: pc(at(from)), width: pc(at(to) - at(from)) }}
                />
              )}
            </span>
          </div>
        );
      })}
      <div class="lx">
        {Array.from({ length: Math.floor(total / step) + 1 }, (_, i) => (
          <span key={i} style={{ left: pc(((i * step) / total) * 100) }}>
            {i === 0
              ? "0"
              : step < MIN
                ? `${String((i * step) / 1000)} s`
                : `${String((i * step) / MIN)} min`}
          </span>
        ))}
      </div>
      {(r.kept ?? 0) === 0 ? null : (
        <p class="kept">
          {r.kept} {plural(r.kept ?? 0, "job")} passed in an earlier attempt and{" "}
          {r.kept === 1 ? "was" : "were"} not run again.
        </p>
      )}
    </div>
  );
}

function Fail({
  f,
  start,
  hot = false,
}: {
  f: Failure;
  start: (f: Failure[]) => NonNullable<Begin["from"]>;
  hot?: boolean;
}): JSX.Element {
  const { begin, toast } = useUi();
  const words = f.output.split(/(assertion failed|Timed out|panicked|expected|Error:)/);
  return (
    <div class={`fcard ${hot ? "hot" : ""}`}>
      <b>{f.name}</b>
      <small>
        {f.suite}
        {f.place === undefined ? null : (
          <>
            , <code>{f.place}</code>
          </>
        )}
      </small>
      <pre class="cde">{words.map((w, i) => (i === 1 ? <em key={i}>{w}</em> : w))}</pre>
      <div class="cmd">
        <code>{f.command}</code>
        <button
          type="button"
          class="btn"
          onClick={() => {
            navigator.clipboard.writeText(f.command).then(
              () => {
                toast("Copied", { tick: true });
              },
              () => {
                toast("This browser does not let a page copy");
              },
            );
          }}
        >
          Copy
        </button>
      </div>
      <button
        type="button"
        class="btn toag"
        onClick={() => {
          begin({ from: start([f]) });
        }}
      >
        {ICON.sessions}Send to an agent
      </button>
    </div>
  );
}

const Tests = ({ list, fresh = false }: { list: TestLine[]; fresh?: boolean }): JSX.Element => (
  <div class="tst">
    {list.map((t, i) => (
      <div key={t.name} class={fresh && i === 0 ? "arr" : ""}>
        {t.verdict === "failed" ? <span class="xx">{ICON.cross}</span> : <Tick />}
        <span>{t.name}</span>
        <em>{t.seconds.toFixed(1)} s</em>
      </div>
    ))}
  </div>
);

/** A suite: how it stands in a line, and its tests and its log when it is opened. */
function Suite({ j, r }: { j: Job; r: RunPage }): JSX.Element {
  const [open, set] = useState(false);
  const soFar = (j.passed ?? 0) + (j.failed ?? 0);
  const ran = j.started === undefined || j.ended === undefined ? undefined : j.ended - j.started;
  const about = ((): string => {
    if (j.state === "queued" || j.state === "held")
      return r.state === "cancelled" ? "It never began" : "";
    if (j.state === "running" || j.state === "stopping") {
      if (soFar > 0) return `${String(soFar)} ${plural(soFar, "test")} so far`;
      return j.doing === undefined ? "Getting ready" : `Getting ready: ${j.doing}`;
    }
    if (j.state === "cancelled")
      return ran === undefined ? "It never began" : `Stopped after ${long(ran)}`;
    const time = ran === undefined ? "" : ran < 10_000 ? `${(ran / 1000).toFixed(1)} s` : long(ran);
    return j.checks === undefined || j.checks === 0 ? time : `${checks(j.checks)} in ${time}`;
  })();
  return (
    <>
      <button
        type="button"
        class={`su plain ${open ? "on" : ""}`}
        aria-expanded={open}
        onClick={() => {
          set(!open);
        }}
      >
        {ICON.forward}
        <span>
          <b>{j.name}</b>
          <small>{about}</small>
        </span>
        <span>
          <State
            is={j.state}
            text={
              j.state === "failed" && (j.failures ?? 0) > 0
                ? `${String(j.failures)} failed`
                : undefined
            }
          />
        </span>
      </button>
      {open ? (
        <div class="grown8">
          <div>
            <div class="sux">
              <Inside j={j} r={r} soFar={soFar} />
            </div>
          </div>
        </div>
      ) : null}
    </>
  );
}

function Inside({ j, r, soFar }: { j: Job; r: RunPage; soFar: number }): JSX.Element {
  const log = <Log j={j} r={r} />;
  switch (j.state) {
    case "queued":
    case "held":
      return r.state === "cancelled" ? (
        <p>It was cancelled before it started, so there is no log.</p>
      ) : (
        <p>It has not started yet. Its log is here once it has ended.</p>
      );
    case "running":
    case "stopping":
      if (soFar === 0)
        return (
          <>
            <p style={{ margin: 0 }}>
              No test of it has ended yet. First its machine is set up: tools, packages, and what
              the tests need running.
            </p>
            <div class="tst">
              {(j.steps ?? []).map((s, i, all) => (
                <div key={s.name} class={i === all.length - 1 ? "arr" : ""}>
                  {s.ok ? <Tick /> : <span class="xx">{ICON.cross}</span>}
                  <span>{s.name}</span>
                  <em>{Math.round(s.seconds)} s</em>
                </div>
              ))}
            </div>
          </>
        );
      return (j.last ?? []).length === 0 ? (
        <p>It is running. GitHub gives its log out once it has ended.</p>
      ) : (
        <Tests list={(j.last ?? []).slice(0, 4)} fresh />
      );
    case "cancelled":
      return j.started === undefined ? (
        <p>It was cancelled before it started, so there is no log.</p>
      ) : (
        log
      );
    case "standards":
      return (
        <>
          <p>It never got to its tests: standards could not get its machine ready.</p>
          {log}
        </>
      );
    default:
      return (j.tests ?? []).length === 0 ? (
        <>
          <p>It wrote down no checks of its own. Its log has what it did.</p>
          {log}
        </>
      ) : (
        <>
          <Tests list={j.tests ?? []} />
          {log}
        </>
      );
  }
}

/** A job's log; GitHub is asked for it only when it is wanted, and can take a few seconds. */
function Log({ j, r }: { j: Job; r: RunPage }): JSX.Element {
  const { backend } = useUi();
  const [at, set] = useState<"" | "reads" | { text: string } | { bad: Problem }>("");
  const on = useRef(true);
  useEffect(
    () => () => {
      on.current = false;
    },
    [],
  );
  const read = (): void => {
    set("reads");
    backend.read<{ text: string }>(`runs/${r.repo}/${String(r.id)}/jobs/${String(j.id)}/log`).then(
      (v) => {
        if (on.current) set(v);
      },
      (e: unknown) => {
        const bad = e as Partial<Problem>;
        if (on.current) set({ bad: { code: bad.code ?? "", text: bad.text ?? "" } });
      },
    );
  };
  if (at === "")
    return (
      <button type="button" class="btn" onClick={read}>
        Show the log
      </button>
    );
  if (at === "reads")
    return (
      <>
        <button type="button" class="btn" disabled>
          <span class="spin" />
          Reading the log…
        </button>
        <div class="logl loading">
          {["72%", "88%", "64%", "80%", "52%"].map((w) => (
            <Block key={w} w={w} h={10} />
          ))}
        </div>
      </>
    );
  if ("bad" in at)
    return (
      <>
        <p>
          GitHub did not give the log.
          {at.bad.code === "slow" ? " It took longer than 20 seconds." : ""}
        </p>
        <button type="button" class="btn" onClick={read}>
          Try again
        </button>
      </>
    );
  if (at.text.trim() === "") return <p>Its log is empty: it ended without printing anything.</p>;
  return (
    <pre class="cde log8">
      {at.text.split("\n").map((l, i) => {
        const [, time = "", rest = l] = /^(\d\d:\d\d:\d\d) (.*)$/.exec(l) ?? [];
        const [, mark = "", words = rest] = /^(\$|FAIL|error:|✕|✗)(.*)$/s.exec(rest) ?? [];
        return (
          <span key={i}>
            {time === "" ? null : <s>{time} </s>}
            {mark === "" ? null : mark === "$" ? <u>{mark}</u> : <em>{mark}</em>}
            {words}
            {"\n"}
          </span>
        );
      })}
    </pre>
  );
}
