import type {
  Failure,
  Job,
  Pull,
  PullFile,
  PullPage,
  PullState,
  Run,
  RunPage,
  RunState,
} from "../types.ts";

// Invented pull requests and runs, in every way one can stand.

const M = 60_000;
const H = 60 * M;
const D = 24 * H;

interface Seed {
  r: string;
  n: number;
  t: string;
  ago: number;
  s: PullState;
  review?: "reviewed" | "due";
  b: string;
  f: number;
  bot?: boolean;
  body: string;
  run?: number;
}
const p = (html: string, ...list: string[]): string =>
  `<p>${html}</p>${list.length === 0 ? "" : `<ul>${list.map((l) => `<li>${l}</li>`).join("")}</ul>`}`;
const SEEDS: Seed[] = [
  {
    r: "moi",
    n: 213,
    t: "Containers keep themselves up to date",
    ago: 2 * H,
    s: "ready",
    review: "reviewed",
    b: "updates",
    f: 2,
    run: 903,
    body: p(
      "Every container checks for a newer picture of itself at night, takes it, and goes back to the old one if its health check fails.",
      "Kuma sees the restart as planned",
      "it can be turned off for one container",
    ),
  },
  {
    r: "stellar",
    n: 48,
    t: "The reader works offline",
    ago: 5 * H,
    s: "ready",
    review: "due",
    b: "offline-reader",
    f: 9,
    run: 912,
    body: p(
      "The last forty articles are kept on the device, so the reader opens on a plane.",
      "kept pictures are at most 200 MB",
      "what you read offline is marked later",
    ),
  },
  {
    r: "devbox",
    n: 212,
    t: "The session list scrolls at 120 fps",
    ago: 18 * M,
    s: "waiting",
    b: "session-list",
    f: 3,
    run: 901,
    body: p("Only the rows you can see are drawn.", "measured on an iPhone 15 and on the web"),
  },
  {
    r: "feed",
    n: 38,
    t: "Imports keep the order they were given",
    ago: H,
    s: "failing",
    review: "reviewed",
    b: "import-order",
    f: 3,
    run: 902,
    body: "",
  },
  {
    r: "moi",
    n: 211,
    t: "Bump serde from 1.0.219 to 1.0.221",
    ago: 25 * H,
    s: "ready",
    bot: true,
    b: "dependabot/serde",
    f: 1,
    run: 913,
    body: p(
      'Bumps <a href="https://github.com/serde-rs/serde">serde</a> from 1.0.219 to 1.0.221.',
      "two fixes, no new feature",
    ),
  },
  {
    r: "stellar",
    n: 47,
    t: "The galaxy turns at night",
    ago: 26 * H,
    s: "behind",
    review: "reviewed",
    b: "galaxy-night",
    f: 6,
    run: 914,
    body: p(
      "After ten the galaxy turns slower and dims.",
      "it stands still when motion is reduced",
    ),
  },
  {
    r: "devbox",
    n: 209,
    t: "A health address for dev.",
    ago: 27 * H,
    s: "standards",
    b: "dev-health",
    f: 2,
    run: 904,
    body: p(
      "Any monitor can ask <code>/api/v1/health</code> on dev. how it is.",
      "asking never wakes devbox",
    ),
  },
  {
    r: "feed",
    n: 37,
    t: "Send on return",
    ago: 2 * D,
    s: "conflicts",
    b: "send-return",
    f: 4,
    body: p(
      "Return sends the thought, Shift and Return makes a new line.",
      "the same on the phone",
    ),
  },
  {
    r: "moi",
    n: 208,
    t: "Busy swap says what fixes it",
    ago: 2 * D + H,
    s: "checking",
    review: "reviewed",
    b: "busy-swap",
    f: 3,
    run: 915,
    body: p(
      "When a swap finds the port taken, it names the process and the command that frees it.",
      "said by <code>moi doctor</code> too",
    ),
  },
  {
    r: "moi",
    n: 209,
    t: "Bump tokio from 1.47 to 1.48",
    ago: 28 * H,
    s: "ready",
    bot: true,
    b: "dependabot/tokio",
    f: 1,
    run: 916,
    body: p("Bumps tokio from 1.47 to 1.48."),
  },
  {
    r: "stellar",
    n: 45,
    t: "Bump vite from 7.2 to 7.3",
    ago: 2 * D + 2 * H,
    s: "waiting",
    bot: true,
    b: "dependabot/vite",
    f: 2,
    run: 901,
    body: p("Bumps vite from 7.2 to 7.3."),
  },
  {
    r: "devbox",
    n: 207,
    t: "Try a smaller page cache",
    ago: 3 * D,
    s: "draft",
    b: "page-cache",
    f: 1,
    run: 917,
    body: p(
      "Is 256 MB of page cache enough for four agents? Not to be merged yet.",
      "measured with four sessions",
    ),
  },
];
const PAST: (Seed & { ended: number })[] = [
  {
    r: "moi",
    n: 210,
    t: "The terminal keeps its session",
    ago: 6 * H,
    ended: 50 * M,
    s: "merged",
    b: "keep-session",
    f: 3,
    run: 918,
    body: p(
      "A terminal is no longer lost when its connection is.",
      "the last 2,000 lines come back",
    ),
  },
  {
    r: "feed",
    n: 36,
    t: "One tap to write",
    ago: 9 * H,
    ended: 2 * H,
    s: "merged",
    b: "one-tap",
    f: 2,
    run: 919,
    body: p("One tap opens the keyboard."),
  },
  {
    r: "stellar",
    n: 46,
    t: "Drafts are kept offline",
    ago: 2 * D,
    ended: 26 * H,
    s: "merged",
    b: "drafts",
    f: 4,
    run: 920,
    body: p("A draft survives a closed tab."),
  },
  {
    r: "moi",
    n: 207,
    t: "Bump rayon from 1.10.0 to 1.11.0",
    ago: 2 * D,
    ended: 27 * H,
    s: "closed",
    bot: true,
    b: "dependabot/rayon",
    f: 1,
    body: p(
      'Bumps <a href="https://github.com/rayon-rs/rayon">rayon</a> from 1.10.0 to 1.11.0.',
      "replaced by a newer one",
    ),
  },
  {
    r: "devbox",
    n: 204,
    t: "Workers stop when they are told",
    ago: 4 * D,
    ended: 2 * D + 2 * H,
    s: "merged",
    b: "workers",
    f: 5,
    run: 921,
    body: p("A worker ends its job before it goes."),
  },
  {
    r: "standards",
    n: 82,
    t: "GitHub links open the dashboard",
    ago: 4 * D,
    ended: 2 * D + 3 * H,
    s: "merged",
    b: "links",
    f: 3,
    run: 922,
    body: p("Every link in a comment leads to the run's own page."),
  },
];
const make =
  (now: number) =>
  (s: Seed & { ended?: number }): Pull => ({
    repo: s.r,
    number: s.n,
    title: s.t,
    author: s.bot === true ? "dependabot" : "you",
    bot: s.bot ?? false,
    state: s.s,
    review: s.review ?? "none",
    branch: s.b,
    commit: "f5a1b41c0d",
    created: now - s.ago - 5000,
    added: 40,
    removed: 12,
    files: s.f,
    ...(s.ended === undefined ? {} : { ended: now - s.ended - 5000 }),
    ...(s.run === undefined ? {} : { run: s.run }),
    ...(s.s === "failing" ? { failures: 1 } : {}),
  });
export const pulls = (now: number): Pull[] => SEEDS.map(make(now));
export const past = (now: number, repo = ""): Pull[] =>
  PAST.filter((s) => repo === "" || s.r === repo).map(make(now));

export function pullPage(pull: Pull, now: number): PullPage {
  const html = `https://github.com/you/${pull.repo}/pull/${String(pull.number)}`;
  if (pull.repo === "feed" && pull.number === 38)
    return {
      ...pull,
      html,
      body: `<p>Rows are cleaned on every core, so an import of a whole country takes a quarter of the time. Follows <a href="/pulls/feed/36">#36</a>, for <a href="https://github.com/you/feed/issues/31">#31</a>.</p><h4>What changed</h4><ul><li><code>Import::read</code> hands rows to <a href="https://github.com/rayon-rs/rayon">rayon</a></li><li>doubled rows are dropped by their id</li></ul><div class="pshot"><span></span><span></span></div><ul class="ckl"><li class="ok"><i>✓</i>measured on a whole country</li><li><i></i>the export reads the new order</li></ul>`,
      notes: [
        {
          id: "n1",
          by: "standards",
          bot: true,
          at: now - 28 * M - 5000,
          html: '<p>4 of 5 suites passed. <code>unit</code> has one failure, and it is this change\'s: <a href="/runs/feed/902">the run</a>.</p>',
        },
        {
          id: "n2",
          by: "claude",
          bot: true,
          at: now - 24 * M - 5000,
          verdict: "changes",
          html: "<p>The rows are collected as each core finishes, so their order is lost. Keep the index, or collect in order.</p>",
        },
        {
          id: "n3",
          by: "you",
          bot: false,
          at: now - 9 * M - 5000,
          at_: "src/import.rs:41",
          html: "<p>Collecting in order is enough here.</p>",
        },
      ],
    };
  const body =
    [...SEEDS, ...PAST].find((s) => s.r === pull.repo && s.n === pull.number)?.body ?? "";
  const said =
    pull.state === "waiting"
      ? "CI has begun."
      : pull.state === "standards"
        ? "4 of 5 suites passed. <code>image</code> could not finish, and it is not this change's."
        : pull.state === "conflicts"
          ? "No run yet: it conflicts with its base."
          : "All 5 suites passed.";
  return {
    ...pull,
    html,
    body,
    notes: [
      { id: "s", by: "standards", bot: true, at: pull.created + M, html: `<p>${said}</p>` },
      ...(pull.review === "reviewed"
        ? [
            {
              id: "r",
              by: "claude",
              bot: true,
              at: pull.created + 4 * M,
              verdict: "approved" as const,
              html: "<p>It does what it says, and each new path has a test.</p>",
            },
          ]
        : []),
    ],
  };
}

export const FILES: PullFile[] = [
  {
    path: "src/import.rs",
    added: 4,
    removed: 3,
    lines: [
      ["@", null, null, "@@ -38,9 +38,10 @@ impl Import {"],
      [" ", 38, 38, "    pub fn read(&self, rows: Vec<Row>) -> Table {"],
      [" ", 39, 39, "        let seen = Seen::new();"],
      ["-", 40, null, "        let mut out = Vec::new();"],
      ["-", 41, null, "        rows.par_iter().for_each(|r| {"],
      ["-", 42, null, "            out.push(clean(r));"],
      ["+", null, 40, "        let out = rows"],
      ["+", null, 41, "            .par_iter()"],
      ["+", null, 42, "            .map(clean) // keeps their order"],
      ["+", null, 43, "            .collect();"],
      [" ", 43, 44, "        Table::from(out, seen)"],
      [" ", 44, 45, "    }"],
    ],
  },
  {
    path: "web/import.ts",
    added: 2,
    removed: 1,
    lines: [
      ["@", null, null, "@@ -11,4 +11,5 @@"],
      [" ", 11, 11, "export async function load(file) {"],
      ["-", 12, null, "  const rows = await read(file);"],
      ["+", null, 12, '  const rows = await read(file, "ordered");'],
      ["+", null, 13, "  return rows.map(clean);"],
      [" ", 13, 14, "}"],
    ],
  },
  { path: "assets/pin.png", added: 0, removed: 0, lines: [] },
];

const F1: Failure = {
  name: "import::keeps_the_order",
  suite: "unit",
  place: "tests/import.rs:58",
  output:
    'assertion failed: the rows come back in the order they were given\n  left:  ["Harbour Street", "Mill Lane", "Abbey Road"]\n right: ["Abbey Road", "Harbour Street", "Mill Lane"]',
  command: "standards run unit 'import::keeps_the_order'",
};
const F2: Failure = {
  name: "import::drops_doubled_rows",
  suite: "unit",
  place: "tests/import.rs:91",
  output: "expected 200 rows, got 502",
  command: "standards run unit 'import::drops_doubled_rows'",
};
const FLAKE: Failure = {
  name: "map > zooms where the pointer is",
  suite: "e2e",
  place: "tests/map.spec.ts:24",
  output: "Timed out after 5 s waiting for the map to settle",
  command: "standards run e2e 'map > zooms'",
};
export const LOG =
  "08:41:07 $ cargo nextest run --profile ci\n08:41:09 Starting 412 tests across 9 binaries\n08:42:31 FAIL [1.204s] import::keeps_the_order\n08:42:58 Retrying once by itself\n08:42:59 FAIL [1.198s] import::keeps_the_order\n08:43:02 411 passed, 1 failed";

/** Minutes: asked for, started, ended. */
type Lane = [name: string, asked: number, began: number, ended: number];
const LANES: Lane[] = [
  ["static", 0, 0.5, 1.1],
  ["unit", 0.1, 0.6, 2.4],
  ["image", 0.1, 0.4, 2.9],
  ["e2e", 0.2, 0.7, 5.1],
  ["required", 5.1, 5.15, 5.25],
];
export const LENGTH = 5.25;
const NIGHT: Lane[] = Array.from({ length: 14 }, (_, i) => [
  `restore ${["ubuntu", "debian", "fedora", "rocky", "arch", "suse"][i % 6] ?? ""} ${String(i + 1)}`,
  0.2 + i * 0.25,
  0.8 + i * 0.35,
  Math.min(11, 2.2 + i * 0.35 + ((i * 7) % 9) * 0.85),
]);
const CHECKS: Record<string, number> = { static: 4, unit: 412, image: 6, e2e: 23 };
const TESTS = [
  { name: "import::reads_every_column", verdict: "passed" as const, seconds: 0.4 },
  { name: "import::keeps_the_order", verdict: "passed" as const, seconds: 1.2 },
  { name: "import::drops_doubled_rows", verdict: "passed" as const, seconds: 0.9 },
  { name: "tiles::cache_is_bounded", verdict: "passed" as const, seconds: 2.1 },
];
const NEW = [
  "tiles::cache_is_bounded",
  "import::reads_every_column",
  "route::finds_the_shortest_way",
  "import::drops_doubled_rows",
  "map::loads_offline",
  "route::avoids_closed_roads",
  "tiles::reads_once",
];
/** What a job gets ready before its tests, and how long each takes. */
const STEPS: Record<string, [string, number][]> = {
  static: [["tools", 6]],
  unit: [
    ["tools", 6],
    ["packages", 11],
    ["services (postgres)", 9],
  ],
  image: [
    ["tools", 6],
    ["base images", 14],
  ],
  e2e: [
    ["tools", 7],
    ["packages", 12],
    ["browsers (chromium)", 21],
    ["services (postgres)", 9],
  ],
};
const READY = 0.3; // the part of a job that goes into getting ready, here

export type Kind =
  | "passed"
  | "failed"
  | "many"
  | "flaky"
  | "standards"
  | "again"
  | "night"
  | "release"
  | "one"
  | "unexplained"
  | "unread"
  | "half"
  | "stopping"
  | "queued"
  | "held"
  | "planned"
  | "never"
  | "nothing";
export const KINDS: Kind[] = [
  "queued",
  "held",
  "planned",
  "stopping",
  "never",
  "half",
  "nothing",
  "failed",
  "many",
  "unexplained",
  "unread",
  "flaky",
  "standards",
  "again",
  "night",
  "release",
  "one",
];

const TITLE: Partial<Record<Kind, [title: string, repo: string, kind: string, pull?: number]>> = {
  many: ["Imports read on every core", "feed", "Pull request #39", 39],
  failed: ["Imports keep the order they were given", "feed", "Pull request #38", 38],
  night: ["Nightly", "moi", "Nightly"],
  release: ["Release 1.4.0", "moi", "Release"],
  standards: ["A health address for dev.", "devbox", "Pull request #209", 209],
  again: ["The galaxy turns at night", "stellar", "Pull request #47", 47],
  one: ["static on main", "moi", "One suite"],
};

const jobs = (lanes: Lane[], start: number, states: Record<string, RunState> = {}): Job[] =>
  lanes.map(([name, asked, began, ended], i) => {
    const state = states[name] ?? "passed";
    const bad = state === "failed";
    return {
      id: i + 1,
      name,
      state,
      queued: start + asked * M,
      started: start + began * M,
      ended: start + ended * M,
      ...(CHECKS[name] === undefined && !name.startsWith("restore")
        ? {}
        : { checks: CHECKS[name] ?? 8 + i * 3 }),
      ...(name === "unit" || name === "e2e"
        ? {
            tests: TESTS.map((t) =>
              bad && t.name === F1.name ? { ...t, verdict: "failed" as const } : t,
            ),
          }
        : {}),
      ...(name === "unit" && bad ? { failures: 1 } : {}),
    };
  });

/** A run of this kind, as it is once it ended. */
export function run(kind: Kind, now: number, id = 900): RunPage {
  const [title, repo, what, pull] = TITLE[kind] ?? [
    "Containers keep themselves up to date",
    "moi",
    "Pull request #213",
    213,
  ];
  const live = kind === "queued" || kind === "held" || kind === "planned" || kind === "stopping";
  const length =
    kind === "night"
      ? 11
      : kind === "half"
        ? 2.1
        : kind === "again"
          ? 2.1
          : kind === "one"
            ? 1.1
            : LENGTH;
  const start = live ? now - (kind === "stopping" ? 3 * M : 4000) : now - H - 5000;
  const base = {
    repo,
    id,
    title,
    kind: what,
    began: start,
    branch: "import-order",
    commit: "f5a1b41c0d",
    ...(pull === undefined ? {} : { pull }),
    ...(live ? {} : { ended: start + length * M }),
    failed: [],
    flakes: [],
    broken: [],
    minutes: 9,
  };
  const page = (state: RunState, list: Job[], more: Partial<RunPage> = {}): RunPage => ({
    ...base,
    state,
    jobs: list,
    ...more,
  });
  switch (kind) {
    case "queued":
      return page("queued", []);
    case "held":
      return page("held", [], { behind: { id: 903, title: "Tiles are read once" } });
    case "planned":
      return page("running", [], { why: "planned" });
    case "never":
      return page("cancelled", [], { why: "never" });
    case "nothing":
      return page("failed", [], { why: "nothing" });
    case "failed":
      return page("failed", jobs(LANES, start, { unit: "failed", required: "failed" }), {
        failed: [F1],
      });
    case "many":
      return page(
        "failed",
        jobs(LANES, start, { unit: "failed", required: "failed" }).map((j) =>
          j.name === "unit" ? { ...j, failures: 12 } : j,
        ),
        { failed: [F1, F2], all: 12 },
      );
    case "unexplained":
      return page("failed", jobs(LANES, start, { image: "failed", required: "failed" }));
    case "unread":
      return page(
        "failed",
        jobs(LANES, start, { unit: "failed", required: "failed" }).map(
          ({ checks: _, tests: __, failures: ___, ...j }) => j,
        ),
      );
    case "flaky":
      return page("passed", jobs(LANES, start), { flakes: [FLAKE] });
    case "standards":
      return page("standards", jobs(LANES, start, { image: "standards", required: "standards" }), {
        broken: [
          {
            name: "download base images",
            output: "registry-1.docker.io answered 503 four times in 60 s",
          },
        ],
      });
    case "again":
      return page(
        "passed",
        jobs(
          [
            ["unit", 0, 0.3, 1.9],
            ["required", 1.9, 2, 2.1],
          ],
          start,
        ),
        { kept: 3, attempt: 3 },
      );
    case "night":
      return page("passed", jobs(NIGHT, start), { minutes: 47 });
    case "one":
      return page("passed", jobs(LANES.slice(0, 1), start), { minutes: 1 });
    case "half":
      return page(
        "cancelled",
        jobs(
          LANES.map(([n, a, b, e]): Lane => [n, Math.min(a, 2), Math.min(b, 2), Math.min(e, 2.1)]),
          start,
          { e2e: "cancelled", image: "cancelled", required: "cancelled" },
        ).map((j) => {
          if (j.name !== "required") return j;
          const { started: _, ...rest } = j;
          return rest;
        }),
        { minutes: 4 },
      );
    case "stopping":
      return {
        ...running(now, 3),
        state: "stopping",
        jobs: running(now, 3).jobs.map((j) =>
          j.ended === undefined && j.started !== undefined
            ? { ...j, state: "stopping" as const }
            : j,
        ),
      };
    default:
      return page("passed", jobs(LANES, start));
  }
}

/** A run some minutes after it began, with what its jobs say of themselves by then. */
export function running(
  now: number,
  t: number,
  o: { id?: number; early?: boolean; bad?: boolean } = {},
): RunPage {
  const start = now - t * M;
  const whole = run(o.early === true ? "failed" : "passed", now, o.id ?? 900);
  const { ended: _, ...rest } = whole;
  const over = t >= LENGTH;
  return {
    ...rest,
    began: start,
    ...(over ? { ended: start + LENGTH * M } : {}),
    state: over ? (o.early === true ? "failed" : "passed") : "running",
    failed: o.bad === true ? [F1] : [],
    jobs: LANES.map(([name, asked, began, ended], i): Job => {
      const job = { id: i + 1, name, queued: start + asked * M };
      if (t < began) return { ...job, state: "queued" };
      const done = jobs(
        LANES,
        start,
        o.early === true ? { unit: "failed", required: "failed" } : {},
      )[i];
      if (t >= ended && done !== undefined) return done;
      const steps = STEPS[name] ?? [];
      const part = (t - began) / ((ended - began) * READY);
      const ready = part >= 1 ? steps.length : Math.floor(part * steps.length);
      const soFar =
        part < 1
          ? 0
          : Math.floor(
              ((CHECKS[name] ?? 0) * (t - began - (ended - began) * READY)) /
                ((ended - began) * (1 - READY)),
            );
      const k = Math.floor(t * 2.2);
      const doing = steps[ready]?.[0];
      return {
        ...job,
        state: "running",
        started: start + began * M,
        steps: steps.slice(0, ready).map(([n, seconds]) => ({ name: n, seconds, ok: true })),
        ...(doing === undefined ? {} : { doing }),
        passed: soFar,
        failed: 0,
        last:
          soFar === 0
            ? []
            : [
                ...(o.early === true && name === "unit" && t > 1.9
                  ? [{ name: F1.name, verdict: "failed" as const, seconds: 1.2 }]
                  : []),
                ...Array.from({ length: Math.min(4, soFar) }, (_x, j) => ({
                  name: NEW[(((k - j) % 7) + 7) % 7] ?? "",
                  verdict: "passed" as const,
                  seconds: 0.3 + ((k - j + 10) % 5) * 0.4,
                })),
              ],
      };
    }),
  };
}

const row =
  (now: number) =>
  (r: {
    id: number;
    t: string;
    r: string;
    k: string;
    ago: number;
    long: number;
    s: RunState;
    checks?: number;
    bad?: number;
    pull?: number;
  }): Run => ({
    repo: r.r,
    id: r.id,
    title: r.t,
    kind: r.k,
    state: r.s,
    began: now - r.ago - 2000,
    ...(r.s === "running" ? {} : { ended: now - r.ago - 2000 + r.long * M }),
    ...(r.checks === undefined ? {} : { checks: r.checks }),
    ...(r.bad === undefined ? {} : { failures: r.bad }),
    ...(r.pull === undefined ? {} : { pull: r.pull }),
    branch: r.k.startsWith("Pull") ? "a-branch" : "main",
    commit: "f5a1b41c0d",
  });
/** Which kind each run of the list is on its own page. */
export const RUN_KIND: Record<number, Kind> = {
  901: "planned",
  902: "failed",
  903: "passed",
  904: "standards",
  905: "flaky",
  906: "night",
  907: "release",
  908: "half",
};
export const runs = (now: number): Run[] =>
  [
    {
      id: 901,
      t: "The session list scrolls at 120 fps",
      r: "devbox",
      k: "Pull request #212",
      ago: 3 * M,
      long: 0,
      s: "running" as const,
      pull: 212,
    },
    {
      id: 902,
      t: "Imports keep the order they were given",
      r: "feed",
      k: "Pull request #38",
      ago: H,
      long: 5,
      s: "failed" as const,
      checks: 445,
      bad: 1,
      pull: 38,
    },
    {
      id: 903,
      t: "Containers keep themselves up to date",
      r: "moi",
      k: "Pull request #213",
      ago: 2 * H,
      long: 5,
      s: "passed" as const,
      checks: 445,
      pull: 213,
    },
    {
      id: 904,
      t: "A health address for dev.",
      r: "devbox",
      k: "Pull request #209",
      ago: 4 * H,
      long: 6,
      s: "standards" as const,
      checks: 418,
      pull: 209,
    },
    {
      id: 905,
      t: "The terminal keeps its session (#210)",
      r: "moi",
      k: "Main",
      ago: 26 * H,
      long: 6,
      s: "passed" as const,
      checks: 445,
    },
    {
      id: 906,
      t: "Nightly",
      r: "moi",
      k: "Nightly",
      ago: 27 * H,
      long: 11,
      s: "passed" as const,
      checks: 1204,
    },
    {
      id: 907,
      t: "Release 1.4.0",
      r: "moi",
      k: "Release",
      ago: 28 * H,
      long: 9,
      s: "passed" as const,
      checks: 451,
    },
    {
      id: 908,
      t: "Send on return",
      r: "feed",
      k: "Pull request #37",
      ago: 29 * H,
      long: 2,
      s: "cancelled" as const,
      pull: 37,
    },
  ].map(row(now));
export const newRun = (now: number): Run => ({
  repo: "stellar",
  id: 912,
  title: "The reader works offline",
  kind: "Pull request #48",
  state: "queued",
  began: now,
  branch: "offline-reader",
  commit: "0c1d2e3f4a",
  pull: 48,
});
