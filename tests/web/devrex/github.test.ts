import { readFileSync } from "node:fs";
import { beforeEach, expect, test } from "vitest";
import { Github, outdates } from "@devbox/devrex/net/github.ts";
import type { Http } from "@devbox/devrex/net/http.ts";
import type { Past, Pull, PullFile, PullPage, RunPage, Runs, Waits } from "@devbox/devrex/types.ts";

// What a standards dashboard answers, as its own demo has it.
const ANSWERS = JSON.parse(
  readFileSync(new URL("../../fixtures/dashboard/answers.json", import.meta.url), "utf8"),
) as Record<string, unknown>;

const ENDED = "2026-12-25T21:13:00Z";

let asked: string[] = [];
let sent: [string, unknown][] = [];
let more: Record<string, unknown> = {};
const github = (): Github =>
  new Github({
    get: (path: string) => {
      asked.push(path);
      const value = more[path] ?? ANSWERS[path];
      return value === undefined
        ? Promise.reject(new Error(`nothing at ${path}`))
        : Promise.resolve({ value });
    },
    call: (_: string, path: string, body: unknown) => {
      sent.push([path, body]);
      return Promise.resolve({});
    },
  } as unknown as Http);

beforeEach(() => {
  asked = [];
  sent = [];
  more = {};
});

const read = async <T>(path: string, g = github()): Promise<T> => (await g.read(path)) as T;

test("the open pull requests say how they stand, without their owner", async () => {
  const { list } = await read<{ list: Pull[] }>("pulls");
  expect(list.map((p) => [p.repo, p.number, p.state, p.review])).toContainEqual([
    "atlas",
    212,
    "failing",
    "due",
  ]);
  expect(list.every((p) => p.created > 1e12)).toBe(true);
});

test("the merged and closed ones come forty at a time", async () => {
  const whole = ANSWERS["pulls/past?repo=&most=40"] as { total: number; pulls: unknown[] };
  more["pulls/past?repo=&most=40"] = { ...whole, total: whole.pulls.length + 7 };
  const past = await read<Past>("pulls?state=past");
  expect(past.left).toBe(7);
  expect(past.repos).toEqual(["atlas", "harbor", "lantern", "standards"]);
  expect(past.list.every((p) => p.state === "merged" || p.state === "closed")).toBe(true);
  more["pulls/past?repo=alex%2Fatlas&most=80"] = { ...whole, total: whole.pulls.length };
  const g = github();
  await g.read("pulls?state=past");
  const next = await read<Past>("pulls?skip=40&state=past&repo=atlas", g);
  expect(next).toMatchObject({ list: [], left: 0 });
});

test("a pull request comes with what was said, and its links open here", async () => {
  const p = await read<PullPage>("pulls/atlas/212");
  expect(p).toMatchObject({ repo: "atlas", number: 212, run: 7682, failures: 1, files: 2 });
  expect(p.html).toBe("https://github.com/alex/atlas/pull/212");
  expect(p.body).toContain('href="/pulls/atlas/210"');
  expect(p.body).toContain('href="https://github.com/alex/atlas/issues/198"');
  expect(p.notes.map((n) => [n.by, n.bot, n.at_])).toEqual([
    ["standards", true, undefined],
    ["alex", false, undefined],
    ["alex", false, "src/import.rs:48"],
  ]);
  expect(p.notes[0]?.html).toContain('href="/runs/atlas/7682"');
});

test("what changed has the numbers of its lines, and says why where there are none", async () => {
  const [code, picture] = await read<PullFile[]>("pulls/atlas/212/files");
  expect(code).toMatchObject({ path: "src/import.rs", added: 5, removed: 4 });
  expect(code?.lines.slice(0, 4)).toEqual([
    ["@", null, null, "@@ -41,9 +41,12 @@ impl Import {"],
    [
      " ",
      41,
      41,
      "    pub fn read(&mut self, rows: impl Iterator<Item = Row>) -> Result<Vec<Row>> {",
    ],
    ["-", 42, null, "        let mut out = Vec::new();"],
    ["-", 43, null, "        for row in rows {"],
  ]);
  expect(picture?.lines).toEqual([]);
  expect(picture?.why).toContain("binary");
  more["pulls/alex/atlas/212/files"] = [
    {
      filename: "a",
      additions: 1,
      deletions: 1,
      patch: "@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file",
    },
  ];
  expect((await read<PullFile[]>("pulls/atlas/212/files"))[0]?.lines).toHaveLength(3);
});

test("the runs say what they are of, and how they ended", async () => {
  const { list, left, repos } = await read<Runs>("runs");
  expect(repos).toContain("atlas");
  expect(left).toBeGreaterThan(0);
  expect(list.map((r) => [r.repo, r.kind, r.state])).toEqual([
    ["atlas", "Pull request #213", "running"],
    ["harbor", "Pull request #41", "passed"],
    ["atlas", "Pull request #212", "failed"],
    ["lantern", "Main", "failed"],
    ["atlas", "Main", "passed"],
    ["atlas", "Pull request #211", "standards"],
    ["atlas", "Nightly", "passed"],
    ["harbor", "Main", "passed"],
  ]);
});

test("a run that failed names its failure and the jobs with it", async () => {
  const r = await read<RunPage>("runs/atlas/7682");
  expect(r.failed).toHaveLength(1);
  expect(r.failed[0]).toMatchObject({
    name: "import::keeps_the_order",
    suite: "unit",
    place: "tests/import.rs:58",
    command: "standards run unit 'import::keeps_the_order'",
  });
  expect(r.flakes).toHaveLength(1);
  expect(r.jobs.map((j) => [j.name, j.state])).toEqual([
    ["static", "passed"],
    ["unit", "failed"],
    ["image", "passed"],
    ["e2e", "passed"],
    ["required", "failed"],
  ]);
  expect(r.jobs[1]).toMatchObject({ failures: 1 });
  expect(r.jobs[4]?.tests).toBeUndefined();
});

test("a run that standards held up blames nothing of the repository", async () => {
  const r = await read<RunPage>("runs/atlas/7692");
  expect(r.state).toBe("standards");
  expect(r.failed).toEqual([]);
  expect(r.broken).toEqual([
    {
      name: "download base images",
      output: "registry-1.docker.io answered 503 four times in 60 s",
    },
  ]);
  expect(r.jobs.some((j) => j.state === "failed")).toBe(false);
});

test("a run that goes shows what its tests have done, and a failure at once", async () => {
  const run = ANSWERS["runs/alex/atlas/7698"] as Record<string, unknown>;
  more["runs/alex/atlas/7698/live"] = [
    {
      job: "unit",
      suite: "unit",
      passed: 14,
      failed: 1,
      skipped: 0,
      ended: false,
      doing: "",
      steps: [{ name: "set up the toolchain", seconds: 6, ok: true }],
      last: [{ name: "route::is_short", verdict: "passed", seconds: 0.2 }],
      broken: [{ name: "route::is_long", verdict: "failed", seconds: 1.5 }],
    },
  ];
  const r = await read<RunPage>("runs/atlas/7698");
  const unit = r.jobs.find((j) => j.name === "unit");
  expect(unit).toMatchObject({ state: "running", passed: 14, failed: 1 });
  expect(unit?.last?.[0]).toEqual({ name: "route::is_short", verdict: "passed", seconds: 0.2 });
  expect(r.failed.map((f) => f.name)).toEqual(["route::is_long"]);
  // Nothing was sent yet: the dashboard answers null.
  more["runs/alex/atlas/7698/live"] = null;
  expect((await read<RunPage>("runs/atlas/7698")).failed).toEqual([]);
  // It was asked to stop.
  more["runs/alex/atlas/7698"] = { ...run, stopping: true };
  const stopping = await read<RunPage>("runs/atlas/7698");
  expect(stopping.state).toBe("stopping");
  expect(stopping.jobs.find((j) => j.name === "unit")?.state).toBe("stopping");
});

test("a run that has no jobs says why", async () => {
  const run = ANSWERS["runs/alex/atlas/7698"] as Record<string, unknown>;
  const as = async (change: Record<string, unknown>): Promise<RunPage> => {
    more["runs/alex/atlas/7698"] = { ...run, jobs: [], ...change };
    return read<RunPage>("runs/atlas/7698");
  };
  expect((await as({ state: "running" })).why).toBe("planned");
  expect((await as({ state: "queued" })).why).toBeUndefined();
  expect((await as({ state: "cancelled", ended: ENDED })).why).toBe("never");
  expect((await as({ state: "failed", ended: ENDED })).why).toBe("nothing");
  // It waits for the run of the same branch before it.
  more["runs?repo=alex%2Fatlas&state=running&most=20"] = {
    total: 1,
    runs: [{ ...run, id: 7600, title: "The one before", state: "running" }],
  };
  expect(await as({ state: "queued", held: true })).toMatchObject({
    state: "held",
    behind: { id: 7600, title: "The one before" },
  });
});

test("what waits is what can be merged and what is red, and nothing of standards' own", async () => {
  const waits = await read<Waits[]>("waits");
  expect(waits.map((w) => [w.k, w.k === "ready" ? w.pull.number : w.run.id])).toEqual([
    ["red", 7670],
    ["ready", 41],
  ]);
});

test("a merge names the commit that was looked at, under the dashboard's own words", async () => {
  const g = github();
  await g.actOnPull("atlas", 212, "merge", "fdcf879");
  await g.actOnPull("atlas", 212, "drop-branch", "fdcf879");
  await g.actOnPull("atlas", 212, "again", "fdcf879");
  await g.actOnRun("atlas", 7682, "again");
  await g.actOnRun("atlas", 7682, "again-all");
  expect(sent).toEqual([
    ["pulls/alex/atlas/212/merge", { commit: "fdcf879" }],
    ["pulls/alex/atlas/212/delete-branch", {}],
    ["pulls/alex/atlas/212/rerun", {}],
    ["runs/alex/atlas/7682/rerun-failed", {}],
    ["runs/alex/atlas/7682/rerun", {}],
  ]);
  // Whose the repository is was asked once.
  expect(asked).toEqual(["waits"]);
});

test("a name makes old what shows it, and nothing else", () => {
  expect(outdates("pull", "alex/atlas#7", "pulls/atlas/7/files")).toBe(true);
  expect(outdates("pull", "alex/atlas#7", "pulls?state=past")).toBe(true);
  expect(outdates("pull", "alex/atlas#7", "pulls/atlas/72")).toBe(false);
  expect(outdates("run", "alex/atlas/9", "pulls/atlas/7")).toBe(true);
  expect(outdates("run", "alex/atlas/9", "pulls/atlas/7/files")).toBe(false);
  expect(outdates("run", "alex/atlas/9", "runs/harbor/9")).toBe(false);
  expect(outdates("live", "alex/atlas/9", "runs")).toBe(false);
  expect(outdates("live", "alex/atlas/9", "runs/atlas/9")).toBe(true);
  expect(outdates("run", "", "runs/harbor/9")).toBe(true);
  expect(outdates("run", "", "sessions")).toBe(false);
});
