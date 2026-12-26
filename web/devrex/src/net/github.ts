import type {
  Failure,
  Job,
  Past,
  Pull,
  PullFile,
  PullPage,
  PullState,
  Run,
  RunPage,
  Runs,
  RunState,
  TestLine,
  Waits,
} from "../types.ts";
import type { PullAct, RunAct } from "../backend.ts";
import type { Http } from "./http.ts";

// Pull requests and runs as the standards dashboard answers them (its openapi.json), made into what
// the pages show. It only ever adds: what is not named here is left out, and a word nobody knows
// here falls back to the plainest one.

interface RawPull {
  repo: string;
  number: number;
  title: string;
  author: string;
  bot: boolean;
  state: string;
  branch: string;
  commit: string;
  created: string;
  ended?: string;
  added: number;
  removed: number;
  files: number;
  url: string;
  merge: string;
  review: string;
}
interface RawRun {
  repo: string;
  id: number;
  attempt: number;
  title: string;
  branch: string;
  commit: string;
  mode: string;
  state: string;
  created: string;
  started: string;
  ended?: string;
  pull?: number;
  stopping?: boolean;
  held?: boolean;
  tests?: number;
  failed?: number;
  minutes?: number;
}
interface RawTest {
  name: string;
  seconds: number;
  verdict: string;
  file?: string;
  line?: number;
  message?: string;
  output?: string;
  command?: string;
}
interface RawStep {
  name: string;
  seconds: number;
  ok: boolean;
  error?: string;
}
interface RawJob {
  id: number;
  name: string;
  state: string;
  queued: string;
  started?: string;
  ended?: string;
  suites?: { tests: RawTest[]; steps: RawStep[] }[];
}
interface RawDetail extends RawRun {
  jobs: RawJob[];
  failures: (RawTest & { suite: string })[];
  flakes: (RawTest & { suite: string })[];
  broken: RawStep[];
}
interface RawGoing {
  job: string;
  suite: string;
  passed: number;
  failed: number;
  doing: string;
  steps: RawStep[];
  last: RawTest[];
  broken: RawTest[];
}
interface RawPage {
  pull: RawPull;
  body: string;
  run?: RawDetail;
  talk: {
    author: string;
    kind: string;
    state?: string;
    body: string;
    file?: string;
    line?: number;
    at: string;
    url: string;
  }[];
}
interface RawFile {
  filename: string;
  additions: number;
  deletions: number;
  patch?: string;
}
interface RawHome {
  needs: { kind: string; link: string; pull?: RawPull }[];
  repos: { name: string; pipeline: string }[];
}

/** How many of a list are asked for at once. */
const PAGE = 40;

const short = (repo: string): string => repo.slice(repo.indexOf("/") + 1);
const at = (iso: string | undefined): number => (iso === undefined ? 0 : Date.parse(iso));

const PULL = new Set<string>([
  "ready",
  "waiting",
  "failing",
  "standards",
  "behind",
  "conflicts",
  "checking",
  "draft",
]);
const RUN = new Set<string>(["queued", "running", "passed", "failed", "standards", "cancelled"]);
const known = <T extends string>(words: Set<string>, word: string, or: T): T =>
  words.has(word) ? (word as T) : or;

function pull(p: RawPull): Pull {
  return {
    repo: short(p.repo),
    number: p.number,
    title: p.title,
    author: p.author,
    bot: p.bot,
    state:
      p.state === "merged" || p.state === "closed"
        ? p.state
        : known<PullState>(PULL, p.merge, "checking"),
    review: p.review === "reviewed" || p.review === "due" ? p.review : "none",
    branch: p.branch,
    commit: p.commit,
    created: at(p.created),
    added: p.added,
    removed: p.removed,
    files: p.files,
    ...(p.ended === undefined ? {} : { ended: at(p.ended) }),
  };
}

const MODE: Record<string, string> = {
  pr: "Pull request",
  main: "Main",
  nightly: "Nightly",
  release: "Release",
  one: "One suite",
};

function run(r: RawRun): Run {
  const state = known<RunState>(RUN, r.state, "running");
  return {
    repo: short(r.repo),
    id: r.id,
    title: r.title,
    kind:
      r.mode === "pr" && r.pull !== undefined
        ? `Pull request #${String(r.pull)}`
        : (MODE[r.mode] ?? "CI"),
    state:
      r.stopping === true ? "stopping" : r.held === true && state === "queued" ? "held" : state,
    // One that was started again is timed from then on.
    began: at(r.attempt > 1 ? r.started : r.created),
    branch: r.mode === "main" ? "main" : r.branch,
    commit: r.commit,
    ...(r.ended === undefined ? {} : { ended: at(r.ended) }),
    ...(r.tests === undefined ? {} : { checks: r.tests }),
    ...(r.failed === undefined || r.failed === 0 ? {} : { failures: r.failed }),
    ...(r.pull === undefined ? {} : { pull: r.pull }),
  };
}

const failed = (t: RawTest): boolean => t.verdict === "failed" || t.verdict === "timed-out";
const test = (t: RawTest): TestLine => ({
  name: t.name,
  seconds: t.seconds,
  verdict: failed(t) ? "failed" : t.verdict === "skipped" ? "skipped" : "passed",
});
const failure = (f: RawTest & { suite: string }): Failure => ({
  name: f.name,
  suite: f.suite,
  output: f.output ?? f.message ?? "",
  command: f.command ?? "",
  ...(f.file === undefined
    ? {}
    : { place: f.line === undefined ? f.file : `${f.file}:${String(f.line)}` }),
});

/** "ci / unit" is what GitHub calls the job "unit" of a workflow that is used by another. */
const jobName = (name: string): string =>
  name.slice(name.lastIndexOf(" / ") + 1).replace(/^\/? ?/, "");

/**
 * How a job stands. GitHub knows only its end: what its suites wrote down says whether a test failed
 * or standards could not go on. In a run that standards held up, nothing of the repository's failed.
 */
function stands(j: RawJob, of: string): RunState {
  const suites = j.suites ?? [];
  if (suites.some((s) => s.tests.some(failed))) return "failed";
  if (suites.some((s) => s.steps.some((x) => !x.ok))) return "standards";
  if (of === "standards" && (j.state === "failed" || j.state === "cancelled")) return "standards";
  return known<RunState>(RUN, j.state, j.ended === undefined ? "running" : "passed");
}

function job(j: RawJob, of: RawDetail, now: RawGoing | undefined): Job {
  const suites = j.suites ?? [];
  const tests = suites.flatMap((s) => s.tests);
  const state = stands(j, of.state);
  const live = now !== undefined && j.ended === undefined;
  return {
    id: j.id,
    name: jobName(j.name),
    state: of.stopping === true && state === "running" ? "stopping" : state,
    queued: at(j.queued),
    ...(j.started === undefined ? {} : { started: at(j.started) }),
    ...(j.ended === undefined ? {} : { ended: at(j.ended) }),
    ...(suites.length === 0
      ? {}
      : {
          checks: tests.filter((t) => t.verdict !== "skipped").length,
          failures: tests.filter(failed).length,
          tests: tests.map(test),
        }),
    ...(live
      ? {
          steps: now.steps.map(({ name, seconds, ok }) => ({ name, seconds, ok })),
          passed: now.passed,
          failed: now.failed,
          last: now.last.map(test),
          ...(now.doing === "" ? {} : { doing: now.doing }),
        }
      : {}),
  };
}

/** A job of an earlier attempt that did not run again: GitHub lists it once more, made after it ended. */
const keptJob = (j: RawJob): boolean => j.ended !== undefined && at(j.ended) < at(j.queued);
const goes = (r: { state: string }): boolean => r.state === "running" || r.state === "queued";

function runPage(r: RawDetail, going: RawGoing[], behind?: RawRun): RunPage {
  const named = new Set(r.failures.map((f) => f.name));
  // A test that fails is there at once, before its suite has written down what it said.
  const early = going.flatMap((g) =>
    g.broken.filter((b) => !named.has(b.name)).map((b) => failure({ ...b, suite: g.suite })),
  );
  const jobs = r.jobs.filter((j) => !keptJob(j));
  const kept = r.jobs.length - jobs.length;
  const all = Math.max(r.failed ?? 0, r.failures.length);
  const why =
    r.jobs.length > 0 || r.state === "queued"
      ? undefined
      : r.state === "running"
        ? "planned"
        : r.state === "cancelled"
          ? "never"
          : "nothing";
  return {
    ...run(r),
    jobs: jobs.map((j) =>
      job(
        j,
        r,
        going.find((g) => g.job === jobName(j.name)),
      ),
    ),
    failed: [...r.failures.map(failure), ...early],
    flakes: r.flakes.map(failure),
    broken: r.broken.map((b) => ({ name: b.name, output: b.error ?? "" })),
    ...(why === undefined ? {} : { why }),
    ...(behind === undefined ? {} : { behind: { id: behind.id, title: behind.title } }),
    ...(kept === 0 ? {} : { kept }),
    ...(all > r.failures.length ? { all } : {}),
    ...(r.attempt > 1 ? { attempt: r.attempt } : {}),
    ...(r.minutes === undefined ? {} : { minutes: Math.round(r.minutes) }),
  };
}

/** The lines of a patch, each with its number before and after. */
function patch(text: string): PullFile["lines"] {
  let was = 0;
  let is = 0;
  return text.split("\n").flatMap((l): PullFile["lines"] => {
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)/.exec(l);
    if (hunk !== null) {
      was = Number(hunk[1]);
      is = Number(hunk[2]);
      return [["@", null, null, l]];
    }
    if (l.startsWith("\\")) return []; // "No newline at end of file"
    if (l.startsWith("+")) return [["+", null, is++, l.slice(1)]];
    if (l.startsWith("-")) return [["-", was++, null, l.slice(1)]];
    return [[" ", was++, is++, l.slice(1)]];
  });
}

const WHO: Record<string, string> = {
  standards: "standards",
  "agent-review": "The agent's review",
};

/** Reads and acts through the gateway, by the names the pages use. */
export class Github {
  /** Whose a repository is: the pages say "feed", the dashboard "you/feed". */
  private readonly owner = new Map<string, string>();
  private repos: string[] | undefined;

  constructor(private readonly http: Http) {}

  static has(path: string): boolean {
    return /^(pulls|runs)([/?]|$)|^waits$/.test(path);
  }

  /** What a page asks for by its own path. */
  async read(path: string): Promise<unknown> {
    const [where = "", query = ""] = path.split("?");
    const [a, repo = "", id = "", rest = "", more = "", last = ""] = where.split("/");
    const q = new URLSearchParams(query);
    if (a === "waits") return this.waits();
    if (repo === "") return a === "pulls" ? this.pulls(q) : this.runs(q);
    const full = await this.full(repo);
    if (a === "pulls") {
      if (rest !== "files") return this.pull(full, id);
      const files = await this.get<RawFile[]>(`pulls/${full}/${id}/files`);
      return files.map((f): PullFile => ({
        path: f.filename,
        added: f.additions,
        removed: f.deletions,
        lines: f.patch === undefined || f.patch === "" ? [] : patch(f.patch),
        ...(f.patch === undefined || f.patch === ""
          ? {
              why: "GitHub shows no difference here: the file is binary, very large, or was only moved.",
            }
          : {}),
      }));
    }
    if (rest === "jobs" && last === "log")
      return this.get<{ text: string }>(`runs/${full}/${id}/jobs/${more}/log`);
    return this.run(full, id);
  }

  private async get<T>(path: string): Promise<T> {
    return (await this.http.get<T>(path)).value;
  }

  private know(repo: string): void {
    this.owner.set(short(repo), repo);
  }

  /** A repository's whole name. One that no list named yet is looked up. */
  private async full(repo: string): Promise<string> {
    if (!this.owner.has(repo)) await this.home();
    return this.owner.get(repo) ?? repo;
  }

  private async home(): Promise<RawHome> {
    const home = await this.get<RawHome>("waits");
    for (const r of home.repos) this.know(r.name);
    this.repos = home.repos.filter((r) => r.pipeline !== "none").map((r) => short(r.name));
    return home;
  }

  private seen(p: RawPull): Pull {
    this.know(p.repo);
    return pull(p);
  }

  private async pulls(q: URLSearchParams): Promise<{ list: Pull[] } | Past> {
    if (q.get("state") !== "past")
      return { list: (await this.get<RawPull[]>("pulls")).map((p) => this.seen(p)) };
    const skip = Number(q.get("skip") ?? "0");
    const repo = q.get("repo") ?? "";
    const of = repo === "" ? "" : await this.full(repo);
    const v = await this.get<{ total: number; pulls: RawPull[]; repos: string[] }>(
      `pulls/past?repo=${encodeURIComponent(of)}&most=${String(skip + PAGE)}`,
    );
    for (const r of v.repos) this.know(r);
    return {
      list: v.pulls.slice(skip).map((p) => this.seen(p)),
      left: Math.max(0, v.total - v.pulls.length),
      repos: v.repos.map(short).toSorted(),
    };
  }

  private async runs(q: URLSearchParams): Promise<Runs> {
    const skip = Number(q.get("skip") ?? "0");
    const repo = q.get("repo") ?? "";
    const of = repo === "" ? "" : await this.full(repo);
    const [v] = await Promise.all([
      this.get<{ total: number; runs: RawRun[] }>(
        `runs?repo=${encodeURIComponent(of)}&state=${q.get("state") ?? ""}&most=${String(skip + PAGE)}`,
      ),
      this.repos === undefined ? this.home() : undefined,
    ]);
    for (const r of v.runs) this.know(r.repo);
    return {
      list: v.runs.slice(skip).map(run),
      left: Math.max(0, v.total - v.runs.length),
      repos: (this.repos ?? []).toSorted(),
    };
  }

  private async run(full: string, id: string): Promise<RunPage> {
    const r = await this.get<RawDetail>(`runs/${full}/${id}`);
    const going = goes(r)
      ? ((await this.get<RawGoing[] | null>(`runs/${full}/${id}/live`).catch(() => null)) ?? [])
      : [];
    if (r.held !== true || r.state !== "queued") return runPage(r, going);
    // Runs of one branch go one after the other: which one this waits for, where that is known.
    const { runs } = await this.get<{ runs: RawRun[] }>(
      `runs?repo=${encodeURIComponent(full)}&state=running&most=20`,
    ).catch(() => ({ runs: [] }));
    const first = runs.find((x) => x.id < r.id && x.branch === r.branch && x.mode !== "one");
    return runPage(r, going, first);
  }

  private async pull(full: string, n: string): Promise<PullPage> {
    const v = await this.get<RawPage>(`pulls/${full}/${n}`);
    return {
      ...this.seen(v.pull),
      html: v.pull.url,
      body: this.links(v.body),
      ...(v.run === undefined
        ? {}
        : {
            run: v.run.id,
            ...(v.run.failures.length === 0 ? {} : { failures: v.run.failures.length }),
          }),
      notes: v.talk.map((t, i) => {
        const said = t.state?.toLowerCase();
        return {
          id: `${t.at}-${String(i)}`,
          by: WHO[t.kind] ?? t.author,
          bot: t.kind in WHO || t.author.endsWith("[bot]"),
          at: at(t.at),
          html: this.links(t.body),
          ...(said === "approved"
            ? { verdict: "approved" as const }
            : said === "changes_requested"
              ? { verdict: "changes" as const }
              : {}),
          ...(t.file === undefined
            ? {}
            : { at_: t.line === undefined ? t.file : `${t.file}:${String(t.line)}` }),
        };
      }),
    };
  }

  /** A link to something there is a page for here opens it here. */
  private links(html: string): string {
    return html.replaceAll(
      /href="(?:https:\/\/[^"/]+)?\/(pulls|runs)\/([\w.-]+)\/([\w.-]+)\/(\d+)"/g,
      (_all, kind: string, owner: string, name: string, id: string) => {
        this.know(`${owner}/${name}`);
        return `href="/${kind}/${name}/${id}"`;
      },
    );
  }

  private async waits(): Promise<Waits[]> {
    const { needs } = await this.home();
    const all = await Promise.all(
      needs.map(async (n): Promise<Waits | undefined> => {
        if (n.kind === "merge")
          return n.pull === undefined ? undefined : { k: "ready", pull: this.seen(n.pull) };
        if (n.kind !== "red" && n.kind !== "nightly" && n.kind !== "release") return undefined;
        const at = /\/runs\/([^/]+\/[^/]+)\/(\d+)/.exec(n.link);
        if (at === null) return undefined;
        return this.get<RawDetail>(`runs/${at[1] ?? ""}/${at[2] ?? ""}`).then(
          (r) => ({ k: "red", run: run(r) }),
          () => undefined,
        );
      }),
    );
    return all.filter((w) => w !== undefined);
  }

  /** A merge names the commit that was looked at: another one is not what was said yes to. */
  async actOnPull(repo: string, n: number, what: PullAct, commit: string): Promise<void> {
    const does = { "drop-branch": "delete-branch", again: "rerun" }[what as string] ?? what;
    await this.http.call(
      "POST",
      `pulls/${await this.full(repo)}/${String(n)}/${does}`,
      what === "merge" || what === "merge-anyway" ? { commit } : {},
    );
  }

  async actOnRun(repo: string, id: number, what: RunAct): Promise<void> {
    const does = { again: "rerun-failed", "again-all": "rerun", cancel: "cancel" }[what];
    await this.http.call("POST", `runs/${await this.full(repo)}/${String(id)}/${does}`, {});
  }
}

/**
 * Whether a name of the dashboard's makes one of the pages' paths old: "you/feed#7" is a pull
 * request, "you/feed/123" a run. Without a name it is all of them.
 */
export function outdates(kind: string, name: string, path: string): boolean {
  const at = /^[^/]+\/([^/#]+)[#/](\d+)$/.exec(name);
  if (at === null) return /^(pulls|runs)\b/.test(path);
  const [, repo = "", n = ""] = at;
  const one = `${kind === "pull" ? "pulls" : "runs"}/${repo}/${n}`;
  if (path === one || path.startsWith(`${one}/`)) return true;
  if (kind === "live") return false;
  if (kind === "pull") return /^pulls(\?|$)/.test(path);
  // A run changes how its pull request stands, whichever that is.
  return (
    /^runs(\?|$)/.test(path) || (path.startsWith(`pulls/${repo}/`) && !path.endsWith("/files"))
  );
}
