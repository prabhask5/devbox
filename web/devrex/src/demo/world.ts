import type { Act, Backend, Part, Problem, TerminalLine, TerminalSink } from "../backend.ts";
import { EMPTY, Store } from "../store.ts";
import type { State } from "../store.ts";
import type {
  Block,
  Chat,
  Comment,
  Doc,
  Docs,
  Ended,
  Load,
  MemoryPart,
  PowerNote,
  Pull,
  Run,
  RunPage,
  Schedule,
  Session,
  Settings,
  Shot,
  Waits,
} from "../types.ts";
import type { Pairing } from "../pages/connect.tsx";
import { CHANGES, MODELS, fresh, fromGithub, list, planChat, reviewer, saved } from "./chats.ts";
import { docs, info, markdown, version } from "./docs.ts";
import { FILES, LOG, RUN_KIND, past, pullPage, pulls, run, runs } from "./github.ts";
import type { Kind } from "./github.ts";
import { shots } from "./shots.ts";

// Invented work: a devbox with a few sessions, for looking at. Nothing here reaches a devbox.

const S = 1000;
const M = 60 * S;
const H = 60 * M;
const GIB = 1024 ** 3;

/** The demo's clock starts here every time, so that it always says the same. */
const START = new Date(2026, 11, 24, 23, 10, 0).getTime();
let began = performance.now();
export const now = (): number => START + performance.now() - began;

const wave = (seed: number): number[] =>
  Array.from({ length: 30 }, (_, i) =>
    Math.round(
      14 + 76 * Math.abs(Math.sin(i * seed * 0.37 + seed) * Math.cos(i * 0.21 + seed * 2)),
    ),
  );

export const sessions = (): Session[] => [
  {
    id: "list",
    agent: "cc",
    title: "Session list",
    place: "devbox",
    state: "run",
    status: "Running tests",
    started: START - 12 * M - 5 * S,
    activity: wave(3),
    docs: [],
    preview: [
      [["$", "dim"], [" qa web --route /sessions"]],
      [["dev stack up in 2.1 s", "dim"]],
      [["▸", "ok"], [" scrolling 500 rows…"]],
    ],
  },
  {
    id: "gateway",
    agent: "cx",
    title: "Gateway passkeys",
    place: "devbox",
    state: "run",
    status: "Writing code",
    started: START - 25 * M - 5 * S,
    activity: wave(8),
    docs: [],
    preview: [
      [["edit", "dim"], [" gateway/auth/passkey.go"]],
      [["+ func (s *Store) Verify(", "ok"]],
      [["+     ctx, credID []byte,", "ok"]],
    ],
  },
  {
    id: "passkey",
    agent: "cc",
    title: "Passkey sign-in",
    place: "devbox",
    state: "need",
    status: "Waiting on you",
    started: START - H - 5 * S,
    activity: wave(4),
    docs: [],
    preview: [
      [["plan", "dim"], [" cookie, then code-server"]],
      [["? How long should the", "ask"]],
      [["  sign-in cookie last", "ask"]],
    ],
    ask: {
      id: "q1",
      questions: [
        {
          text: "How long should the sign-in cookie last?",
          options: [{ label: "30 days" }, { label: "Until it closes" }],
        },
      ],
      at: START - 2 * M - 5 * S,
    },
  },
  {
    id: "init",
    agent: "cx",
    title: "moi init tests",
    place: "moi",
    state: "need",
    status: "Waiting on you",
    started: START - 2 * H - 5 * S,
    activity: wave(6),
    docs: [],
    preview: [
      [["$", "dim"], [" cargo test init"]],
      [
        ["14 passed", "ok"],
        [", 1 ignored", "dim"],
      ],
      [["? real btrfs pool or fake", "ask"]],
    ],
    ask: {
      id: "q2",
      questions: [
        {
          text: "A real btrfs pool in the test, or the fake one?",
          options: [{ label: "Fake pool" }, { label: "Real pool" }],
        },
      ],
      at: START - 12 * M - 5 * S,
    },
  },
  {
    id: "logs",
    agent: "tm",
    title: "logs",
    place: "devbox",
    note: "tail -f",
    state: "run",
    status: "Streaming",
    started: START - 96 * M - 5 * S,
    activity: wave(5),
    docs: [],
    preview: [
      [["00:41:07", "dim"], [" GET /planner 200"]],
      [["00:41:09", "dim"], [" build "], ["done", "ok"], [" 0.4 s"]],
      [["00:41:12", "dim"], [" GET /api/day 200"]],
    ],
  },
  {
    id: "offline",
    agent: "cc",
    title: "stellar offline cache",
    place: "stellar",
    state: "sleep",
    status: "Resumes 14:00",
    started: START - 3 * H,
    activity: wave(2),
    docs: [],
    preview: [
      [["usage limit reached", "dim"]],
      [["saved at step 4 of 6", "dim"]],
      [["resumes at 14:00", "dim"]],
    ],
  },
  {
    id: "lint",
    agent: "oc",
    title: "feed lint fix",
    place: "feed",
    state: "fail",
    status: "Exited with an error",
    started: START - 40 * M,
    activity: wave(7),
    docs: [],
    preview: [
      [["$", "dim"], [" pnpm lint"]],
      [["✕ 3 problems (3 errors)", "bad"]],
      [["exit code 2", "bad"]],
    ],
    ask: {
      id: "q3",
      questions: [
        {
          text: "Stopped: eslint exited with code 2",
          options: [],
        },
      ],
      at: START - 25 * M - 5 * S,
      stopped: true,
    },
  },
  {
    id: "code",
    agent: "tm",
    title: "~/code",
    place: "devbox",
    note: "zsh",
    state: "idle",
    status: "Idle",
    started: START - 5 * H,
    activity: wave(1),
    docs: [],
    preview: [
      [["~/code", "ok"], [" git status"]],
      [["On branch main, clean", "dim"]],
      [["~/code", "ok"], [" ▌"]],
    ],
  },
];

const part = (name: string, gib: number, kind: MemoryPart["kind"]): MemoryPart => ({
  name,
  bytes: gib * GIB,
  kind,
});
const line = (more = 0): number[] =>
  Array.from(
    { length: 48 },
    (_, i) => (2.5 + more + Math.sin(i / 6) * 0.35 + Math.sin(i * 1.7) * 0.07 + i * 0.016) * GIB,
  );

/** With `left`, a closed terminal's containers still run and hold their memory. */
export const load = (left = false): Load => ({
  memory: {
    total: 5 * GIB,
    parts: [
      part("Session list", 1.15, "session"),
      part("Gateway passkeys", 740 / 1024, "session"),
      part("moi init tests", 520 / 1024, "session"),
      part("~/code", 60 / 1024, "session"),
      ...(left ? [part("The feed app's containers", 1.1, "leftover")] : []),
      part("The system", 980 / 1024, "system"),
    ],
  },
  cpus: 3,
  cpu: 0.41,
  disk: { used: 31 * GIB, total: 60 * GIB },
  history: line(left ? 1.1 : 0),
  keeping: [
    {
      id: "k1",
      name: "The feed app's containers",
      why: "Their terminal closed 2 h ago",
      leftover: true,
      bytes: 1.1 * GIB,
    },
    {
      id: "k2",
      name: "npm run dev in ~/code",
      why: "Running for 40 min",
      leftover: false,
      bytes: 0,
    },
  ],
  awake: "Claude Code is working.",
  room: 2,
});

const at = (daysAgo: number, h: number): number =>
  new Date(2026, 11, 24 - daysAgo, h, 0, 0).getTime();
const history = (): Ended[] => [
  {
    id: "h1",
    agent: "cc",
    title: "Boot screen",
    summary: "Full-screen power-up with the mascot, five wake phases and real timings.",
    ended: at(0, 20),
    took: 72 * M,
    files: 14,
    tokens: 212_000,
  },
  {
    id: "h2",
    agent: "cx",
    title: "Dashboard page",
    summary: "Needs-you cards you can answer in place, and the reactor ring.",
    ended: at(0, 18),
    took: 48 * M,
    files: 9,
    tokens: 140_000,
  },
  {
    id: "h3",
    agent: "cc",
    title: "Why does moi up hang on Fedora?",
    summary: "firewalld blocked the bridge. The fix opens it and says so in doctor.",
    ended: at(2, 15),
    took: 22 * M,
    files: 2,
    tokens: 61_000,
  },
  {
    id: "h4",
    agent: "oc",
    title: "Ghostty theme tweaks",
    summary: "You closed it: the colours were wrong in the light theme.",
    ended: at(3, 11),
    took: 9 * M,
    files: 1,
    tokens: 18_000,
  },
];

const settings = (): Settings => ({
  notify: { needs: "now", ci: "now", system: "now" },
  quiet: { on: true, from: "22:00", to: "07:00" },
  agents: [
    { kind: "cc", signedIn: true, plan: "Max plan", models: MODELS },
    {
      kind: "cx",
      signedIn: true,
      plan: "ChatGPT Pro",
      models: [{ name: "GPT-5.5", about: "for hard work", efforts: ["Low", "Medium", "High"] }],
    },
    { kind: "oc", signedIn: false, models: [] },
  ],
  start: { agent: "last", model: "Opus", effort: "High" },
  connections: [
    { id: "github", name: "GitHub", state: "in", builtIn: "Built in, with your token" },
    { id: "linear", name: "Linear", state: "in" },
    { id: "sentry", name: "Sentry", state: "out" },
  ],
  dashboard: { address: "ci.example.com" },
  mac: { name: "MacBook Pro", connected: true, about: "macOS 26, Xcode 26.6", agents: true },
  computers: [{ id: "k1", name: "MacBook Pro", seen: START - 4 * M - 5 * S }],
  machines: {
    used: 412,
    free: 2000,
    now: [
      {
        id: "m1",
        session: "saved",
        title: "Saved page",
        system: "Linux",
        cpus: 4,
        memory: 16 * GIB,
        state: "up",
        since: START - 12 * M - 5 * S,
      },
      {
        id: "m2",
        session: "list",
        title: "Session list",
        system: "Linux",
        cpus: 4,
        memory: 16 * GIB,
        state: "starting",
        since: START - 9 * S,
      },
    ],
  },
  devices: [
    { id: "d1", name: "MacBook Pro", how: "Passkey", here: true, seen: START },
    { id: "d2", name: "iPhone", how: "Passkey, web app", here: false, seen: START - H },
  ],
  pin: true,
  repos: [
    { name: "devbox", state: "2 new commits, 3 min ago" },
    { name: "feed", state: "Current, 3 min ago" },
    { name: "stellar", state: "Your changes were kept: 1 file differs", kept: true },
    ...[
      "moi",
      "dotfiles",
      "standards",
      "notes",
      "site",
      "maps",
      "recipes",
      "budget",
      "photos",
      "tiles",
      "keyboard",
      "weather",
      "radio",
      "garden",
      "blog",
    ].map((name) => ({ name, state: "All current" })),
  ],
  docsRepo: { name: "you/devbox-docs", waiting: 0 },
  keys: ["esc", "tab", "ctrl", "↑", "↓", "|", "~", "/"],
  look: "system",
  version: "2.0.0",
});

const schedules = (): Schedule[] => [
  {
    id: "sc1",
    agent: "cc",
    title: "Morning check of open pull requests",
    text: "Look at my open pull requests. Fix what is red, and tell me what needs me.",
    repeat: "weekdays",
    at: "07:00",
    on: true,
    next: new Date(2026, 11, 25, 7, 0).getTime(),
  },
  {
    id: "sc2",
    agent: "cx",
    title: "Update dependencies in feed",
    text: "Update the dependencies of feed, and open a pull request.",
    repeat: "weekly",
    day: 1,
    at: "03:00",
    on: true,
    next: new Date(2026, 11, 28, 3, 0).getTime(),
  },
  {
    id: "sc3",
    agent: "cc",
    title: "Release notes for the week",
    text: "Write the release notes for the week as a doc.",
    repeat: "weekly",
    day: 5,
    at: "17:00",
    on: false,
  },
];

const today = (h: number, m: number): number => new Date(2026, 11, 24, h, m).getTime();
const log = (): PowerNote[] => [
  { at: START, what: "awake", text: "Awake", why: "Claude Code is working in Session list" },
  { at: today(20, 56), what: "woke", text: "Woke in 21 s", why: "You, on MacBook Pro" },
  {
    at: today(18, 40),
    what: "slept",
    text: "Went to sleep",
    why: "Nothing had run for 5 minutes. 3.1 GiB saved",
  },
  { at: today(18, 39), what: "off", text: "Sleep called off", why: "You pressed a key in ~/code" },
  {
    at: today(7, 0),
    what: "woke",
    text: "Woke in 24 s",
    why: "A schedule: Morning check of open pull requests",
  },
];
const waits = (): Waits[] => {
  const ready = pulls(START)[0];
  const red = runs(START)[1];
  return [
    ...(ready === undefined ? [] : [{ k: "ready" as const, pull: ready }]),
    ...(red === undefined
      ? []
      : [
          {
            k: "red" as const,
            run: { ...red, branch: "main", failures: 1, ended: START - 40 * M - 5 * S },
          },
        ]),
  ];
};

const G = "\u001b[32m";
const D = "\u001b[90m";
const X = "\u001b[0m";
const AGENT_SCREEN = [
  `${G}~/code/devrex${X} qa web --route /sessions`,
  `${D}dev stack up in 2.1 s${X}`,
  "",
  "scrolled 500 rows in 4.1 s",
  `frame p50 ${G}4.2 ms${X}  p95 ${G}6.8 ms${X}  dropped ${G}0${X}`,
  `${G}✓ passed${X}`,
  "",
  `${G}~/code/devrex${X} git push -u origin session-list`,
  `${D}3 commits, branch session-list${X}`,
  "",
  `${G}~/code/devrex${X} `,
];
const SHELL_SCREEN = [
  `${G}~/code${X} ls`,
  "devbox  devrex  dotfiles  feed  moi  stellar",
  "",
  `${G}~/code${X} cd moi && cargo test --quiet`,
  "running 412 tests",
  `${D}........................................${X}`,
  `${G}test result: ok.${X} 412 passed; 0 failed`,
  "",
  `${G}~/code/moi${X} docker ps --format "{{.Names}}"`,
  "stellar-dev",
  "stellar-db",
  "feed-dev",
  "",
  `${G}~/code/moi${X} `,
];

const LOG_SCREEN = [
  `${G}~/code/stellar${X} tail -f dev.log`,
  `${D}00:40:58${X} dev server on :5173`,
  `${D}00:41:02${X} GET / 200`,
  `${D}00:41:07${X} GET /planner 200`,
  `${D}00:41:08${X} src/Day.tsx changed`,
  `${D}00:41:09${X} build ${G}done${X} 0.4 s`,
  `${D}00:41:12${X} GET /api/day 200`,
  "",
];
const SCREENS: Record<string, string[]> = { code: SHELL_SCREEN, logs: LOG_SCREEN };

const awake = (): State => ({
  ...EMPTY,
  seen: START,
  power: { state: "awake", since: START - 134 * M - 5 * S, after: 5 * M },
  sessions: sessions(),
  load: load(),
  history: history(),
  settings: settings(),
  docs: { list: [], bin: [] },
  schedules: schedules(),
  waits: waits(),
  log: log(),
  chats: {
    list: list(),
    saved: saved("shots", START),
    passkey: planChat("done"),
    gateway: planChat("builds"),
  },
});

interface Hears {
  path: string;
  got: (v: unknown) => void;
  bad: (p: Problem) => void;
}
const query = (path: string): URLSearchParams => new URLSearchParams(path.split("?")[1] ?? "");

export class World implements Backend {
  readonly demo = true;
  readonly store = new Store();
  /** What the next acts are refused with, to show a refusal. */
  refuse: string | undefined;
  /** How long GitHub takes to answer. */
  slow = 700;
  /** How fast the demo plays: what takes time here takes it at that speed too. */
  rate = 1;
  /** Called with each act, so that a moment can play what comes of it. */
  onAct: ((a: Act) => void) | undefined;
  /** What a page is given instead of what the world has; undefined waits. */
  private readonly forced = new Map<string, { v: unknown } | { bad: Problem } | undefined>();
  private readonly hears = new Set<Hears>();
  readonly sinks = new Set<TerminalSink>();
  docs = docs(START);
  pulls: Pull[] = pulls(START);
  runs: Run[] = runs(START);
  runPages = new Map<number, RunPage>();
  shots: Shot[] = shots();
  pairing: Pairing["state"] = "waits";
  closing = { commits: 2, files: 3 };

  constructor() {
    this.reset();
  }

  reset(change: Partial<State> = {}): void {
    began = performance.now();
    this.refuse = undefined;
    this.slow = 700;
    this.onAct = undefined;
    this.waking = {};
    this.forced.clear();
    this.docs = docs(START);
    this.pulls = pulls(START);
    this.runs = runs(START);
    this.runPages.clear();
    this.shots = shots();
    this.pairing = "waits";
    this.closing = { commits: 2, files: 3 };
    this.store.reset({ ...awake(), docs: this.docList(), ...change });
    this.tell("");
  }

  /** Forgets a part, so that its page shows its shape until it is given again. */
  hide(...parts: Part[]): void {
    this.store.reset(
      Object.fromEntries(
        Object.entries(this.store.state).filter(
          ([k, v]) => v !== undefined && !parts.some((p) => p === k),
        ),
      ) as unknown as State,
    );
  }

  set(change: Partial<State>): void {
    const { power } = change;
    this.store.set(power === undefined ? change : { ...change, power: { after: 5 * M, ...power } });
  }

  session(id: string, change: Partial<Session> | "gone"): void {
    const list = this.store.state.sessions ?? [];
    this.set({
      sessions:
        change === "gone"
          ? list.filter((s) => s.id !== id)
          : list.map((s) => (s.id === id ? { ...s, ...change } : s)),
    });
  }
  /** Puts a session on top, or in place of the one with its id. */
  put(s: Session): void {
    const list = this.store.state.sessions ?? [];
    this.set({
      sessions: list.some((x) => x.id === s.id)
        ? list.map((x) => (x.id === s.id ? s : x))
        : [s, ...list],
    });
  }

  answered(id: string, status = "Writing code"): void {
    const list = this.store.state.sessions ?? [];
    this.set({
      sessions: list.map((s) => {
        if (s.id !== id) return s;
        const { ask: _, ...next } = s;
        return { ...next, state: "run", status };
      }),
    });
  }

  load(change: Partial<Load>): void {
    const had = this.store.state.load;
    if (had !== undefined) this.set({ load: { ...had, ...change } });
  }

  chatSet(id: string, f: Chat | ((c: Chat) => Chat)): void {
    const had = this.store.state.chats[id] ?? fresh("");
    this.set({
      chats: { ...this.store.state.chats, [id]: typeof f === "function" ? f(had) : f },
    });
  }

  // Docs

  private docList(): Docs {
    const all = [...this.docs.values()];
    return {
      list: all
        .filter((d) => d.deleted === undefined && d.title !== "")
        .map(info)
        .toSorted((a, b) => b.changed - a.changed),
      bin: all.filter((d) => d.deleted !== undefined).map(info),
    };
  }
  doc(id: string, change: Partial<Doc> | ((d: Doc) => Doc)): void {
    const had = this.docs.get(id);
    if (had === undefined) return;
    const next = typeof change === "function" ? change(had) : { ...had, ...change };
    next.markdown = markdown(next.blocks);
    this.docs.set(id, next);
    this.set({ docs: { ...this.store.state.docs, ...this.docList() } });
    this.tell(`docs/${id}`);
  }
  block(doc: string, id: string, f: (b: Block) => Block): void {
    this.doc(doc, (d) => ({
      ...d,
      changed: now(),
      blocks: d.blocks.map((b) => (b.id === id ? f(b) : b)),
    }));
  }
  comment(doc: string, id: string, change: Partial<Comment>): void {
    this.doc(doc, (d) => ({
      ...d,
      comments_: d.comments_.map((c) => (c.id === id ? { ...c, ...change } : c)),
    }));
  }

  // What pages read by their path

  /** Gives the pages of a path something else than the world has, or nothing until it is known. */
  force(path: string, v?: { v: unknown } | { bad: Problem }): void {
    this.forced.set(path, v);
    this.tell(path);
  }
  unforce(path: string): void {
    this.forced.delete(path);
    this.tell(path);
  }
  tell(path: string): void {
    for (const h of [...this.hears]) if (h.path.startsWith(path)) this.answer(h);
  }
  private answer(h: Hears): void {
    const base = h.path.split("?")[0] ?? "";
    const key = this.forced.has(h.path) ? h.path : base;
    if (this.forced.has(key)) {
      const f = this.forced.get(key);
      if (f === undefined) return;
      if ("bad" in f) h.bad(f.bad);
      else h.got(f.v);
      return;
    }
    const v = this.find(h.path);
    if (v === undefined) h.bad({ code: "gone", text: "It is not there" });
    else h.got(v);
  }
  // eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- as in Backend
  live<T>(path: string, got: (v: T) => void, bad: (p: Problem) => void): () => void {
    const h: Hears = { path, got: got as (v: unknown) => void, bad };
    this.hears.add(h);
    this.answer(h);
    return () => {
      this.hears.delete(h);
    };
  }
  read<T>(path: string): Promise<T> {
    const f = this.forced.get(path);
    if (f !== undefined && "bad" in f)
      return Promise.reject(Object.assign(new Error(f.bad.text), f.bad));
    const v = f === undefined ? this.find(path) : f.v;
    const wait = path.endsWith("/log") ? 1900 : 0;
    return new Promise((done, no) => {
      setTimeout(() => {
        if (v === undefined) no(new Error("It is not there"));
        else done(v as T);
      }, wait / this.rate);
    });
  }

  private find(path: string): unknown {
    const [a = "", b = "", c = "", d = ""] = (path.split("?")[0] ?? "").split("/");
    const q = query(path);
    switch (a) {
      case "docs": {
        const id = b.startsWith("~")
          ? [...this.docs.values()].find((x) => x.title === decodeURIComponent(b.slice(1)))?.id
          : b;
        const doc = this.docs.get(id ?? "");
        if (doc === undefined || c !== "versions") return doc;
        const blocks = version(Number(d));
        return { ...doc, blocks, markdown: markdown(blocks), comments_: [] };
      }
      case "sessions":
        if (c === "screens") return { taken: START - 2 * M - 5 * S, list: this.shots };
        if (c === "changes") return { files: CHANGES, pushed: false };
        if (c === "subagents") return reviewer();
        if (c === "closing")
          return {
            ...this.closing,
            repo: "reader",
            branch: "saved-page",
            pull: 214,
            started: ["a dev server", "Postgres", "a GitHub machine"],
          };
        return undefined;
      case "find": {
        const w = (q.get("q") ?? "").toLowerCase();
        return [
          { kind: "file", name: "List.tsx", where: "web/sessions", value: "List.tsx" },
          { kind: "file", name: "listview.css", where: "web/styles", value: "listview.css" },
          {
            kind: "doc",
            name: "Reading list plan",
            where: "a doc",
            value: "Reading-list-plan",
          },
          { kind: "file", name: "ListRow.tsx", where: "web/sessions", value: "ListRow.tsx" },
          { kind: "file", name: "Saved.tsx", where: "reader", value: "Saved.tsx" },
        ].filter(
          (f) => w === "" || f.name.toLowerCase().includes(w) || (w === "list" && f.kind === "doc"),
        );
      }
      case "history":
        return history()
          .filter((h) =>
            `${h.title} ${h.summary}`.toLowerCase().includes((q.get("q") ?? "").toLowerCase()),
          )
          .map((h) => h.id);
      case "repos":
        return ["main", "session-list", "passkeys"];
      case "dashboard":
        return { address: "ci.example.com", open: "", signs: "K7qX2m", state: this.pairing };
      case "pulls": {
        if (b === "") {
          if (q.get("state") !== "past") return { list: this.pulls };
          if (q.has("skip")) return { list: [], left: 0, repos: [] };
          return {
            list: past(START, q.get("repo") ?? ""),
            left: 184,
            repos: ["devbox", "feed", "moi", "standards", "stellar"],
          };
        }
        const one = [...this.pulls, ...past(START)].find(
          (p) => p.repo === b && p.number === Number(c),
        );
        if (one === undefined) return undefined;
        return d === "files" ? FILES : pullPage(one, START);
      }
      case "runs": {
        if (b === "") {
          if (q.has("skip")) return { list: [], left: 0, repos: [] };
          const list = this.runs.filter(
            (r) =>
              (!q.has("repo") || r.repo === q.get("repo")) &&
              (!q.has("state") || r.state === q.get("state")),
          );
          return { list, left: 612, repos: ["devbox", "feed", "moi", "stellar"] };
        }
        if (d === "jobs") return { text: LOG };
        const id = Number(c);
        return this.runPages.get(id) ?? this.runOf(id, b);
      }
      default:
        return undefined;
    }
  }
  /** The page of a run of the list, told as the list tells it. */
  private runOf(id: number, repo: string): RunPage {
    const kind: Kind = RUN_KIND[id] ?? "passed";
    const page = run(kind, START, id);
    const row = this.runs.find((r) => r.id === id);
    const pull = [...this.pulls, ...past(START)].find((p) => p.run === id && p.repo === repo);
    return {
      ...page,
      repo,
      ...(row === undefined
        ? {}
        : {
            title: row.title,
            kind: row.kind,
            ...(row.pull === undefined ? {} : { pull: row.pull }),
          }),
      ...(pull === undefined ? {} : { title: pull.title, pull: pull.number, branch: pull.branch }),
    };
  }
  pull(repo: string, number: number, change: Partial<Pull> | "gone"): void {
    this.pulls =
      change === "gone"
        ? this.pulls.filter((p) => p.repo !== repo || p.number !== number)
        : this.pulls.map((p) => (p.repo === repo && p.number === number ? { ...p, ...change } : p));
    this.tell("pulls");
  }
  run(id: number, change: Partial<Run>): void {
    this.runs = this.runs.map((r) => (r.id === id ? { ...r, ...change } : r));
    this.tell("runs");
  }
  page(p: RunPage): void {
    this.runPages.set(p.id, p);
    this.tell(`runs/${p.repo}/${String(p.id)}`);
  }

  /** Everything is there, or a moment hides it. */
  need(): () => void {
    return () => undefined;
  }
  look(): void {
    // No notification of the demo's comes from outside it.
  }

  upload(file: File): Promise<string> {
    return Promise.resolve(file.name);
  }

  act(a: Act): Promise<{ id?: string }> {
    this.onAct?.(a);
    if (this.refuse !== undefined) {
      const why = this.refuse;
      return new Promise((_done, no) => {
        setTimeout(() => {
          no(new Error(why));
        }, 500 / this.rate);
      });
    }
    const soon = (ms: number, f: () => void): void => {
      const mine = this.waking;
      setTimeout(() => {
        if (this.waking === mine) f();
      }, ms / this.rate);
    };
    switch (a.do) {
      case "answer":
        soon(320, () => {
          this.answered(a.session);
          this.chatSet(a.session, (c) => ({
            ...c,
            items: [
              ...c.items.filter((i) => i.k !== "ask"),
              { id: `a${a.ask}`, k: "you", text: a.answers.map((x) => x.join(", ")).join("\n") },
            ],
          }));
        });
        break;
      case "send":
        this.chatSet(a.session, (c) => ({
          ...c,
          items: [
            ...c.items,
            {
              id: a.id,
              k: "you",
              text: a.text,
              ...(a.images === undefined ? {} : { images: a.images }),
            },
          ],
        }));
        this.session(a.session, { state: "run", status: "Thinking" });
        break;
      case "interrupt":
        this.session(a.session, { state: "need", status: "Waiting on you" });
        this.chatSet(a.session, (c) => ({
          ...c,
          items: [
            ...c.items.map((i) =>
              i.k === "tools"
                ? {
                    ...i,
                    tools: i.tools.map((t) =>
                      t.ms === undefined && t.said === undefined ? { ...t, stopped: true } : t,
                    ),
                  }
                : i,
            ),
            {
              id: `stop${String(now())}`,
              k: "note",
              icon: "stop",
              text: "You stopped it after 41 s",
            },
          ],
        }));
        break;
      case "model":
        this.chatSet(a.session, (c) => ({ ...c, model: a.model, effort: a.effort }));
        break;
      case "resume": {
        const old = this.store.state.history?.find((h) => h.id === a.session);
        if (old === undefined) {
          this.session(a.session, { state: "run", status: "Working" });
          this.chatSet(a.session, (c) => ({ ...c, items: c.items.filter((i) => i.k !== "dead") }));
        } else {
          this.put({ ...blank(old.agent, old.title, "devbox"), id: old.id });
          this.chatSet(old.id, fresh("Go on where you stopped."));
        }
        break;
      }
      case "end":
        this.session(a.session, "gone");
        break;
      case "start": {
        const { start: s } = a;
        const id = `new${String(Math.round(performance.now()))}`;
        const doc = s.doc;
        soon(500, () => {
          this.chatSet(
            id,
            doc !== undefined
              ? planChat("start")
              : s.repo === "feed" && s.branch !== undefined
                ? fromGithub(
                    s.text.includes("import::") ? "one" : "ask",
                    s.text.split("\n")[0] ?? "",
                  )
                : fresh(s.text),
          );
          this.put({
            ...blank(s.agent, s.agent === "tm" ? "~/code" : title(s.text), s.repo),
            id,
            ...(doc === undefined ? {} : { docs: [doc], doc }),
          });
        });
        return new Promise((done) => {
          setTimeout(() => {
            done({ id });
          }, 520 / this.rate);
        });
      }
      case "spot":
        this.shots = this.shots.map((s) =>
          s.id === a.shot
            ? { ...s, notes: [...s.notes, { id: a.id, x: a.x, y: a.y, text: a.text, sent: false }] }
            : s,
        );
        this.tell("sessions");
        break;
      case "spots-send":
        this.shots = this.shots.map((s) => ({
          ...s,
          notes: s.notes.map((n) => ({ ...n, sent: true })),
        }));
        this.tell("sessions");
        break;
      case "schedule": {
        const all = this.store.state.schedules ?? [];
        const { schedule: s } = a;
        const id = s.id ?? `s${String(now())}`;
        this.set({
          schedules: all.some((x) => x.id === id)
            ? all.map((x) => (x.id === id ? { ...s, id } : x))
            : [{ next: START + 8 * H, ...s, id }, ...all],
        });
        break;
      }
      case "schedule-run": {
        const s = this.store.state.schedules?.find((x) => x.id === a.id);
        if (s !== undefined) this.put(blank(s.agent, s.title, "devbox"));
        break;
      }
      case "machine-stop": {
        const st = this.store.state.settings;
        if (st !== undefined)
          this.set({
            settings: {
              ...st,
              machines: { ...st.machines, now: st.machines.now.filter((m) => m.id !== a.machine) },
            },
          });
        break;
      }
      case "stop":
      case "stop-rest":
        return new Promise((done) => {
          soon(1100, () => {
            const l = this.store.state.load;
            if (l !== undefined) {
              const goes = (k: { id: string; leftover: boolean }): boolean =>
                a.do === "stop-rest" || k.id === a.keeper;
              const left = l.keeping.some((k) => goes(k) && k.leftover);
              this.load({
                keeping: l.keeping.filter((k) => !goes(k)),
                ...(left
                  ? {
                      memory: {
                        ...l.memory,
                        parts: l.memory.parts.filter((p) => p.kind !== "leftover"),
                      },
                    }
                  : {}),
              });
            }
            done({});
          });
        });
      case "keep": {
        const l = this.store.state.load;
        if (l !== undefined)
          this.load({
            keeping: l.keeping.map((k) => (k.id === a.keeper ? { ...k, kept: true } : k)),
          });
        break;
      }
      case "sleep":
        void this.sleep();
        break;
      case "wake":
        if (this.store.state.power.down !== undefined) {
          this.set({
            power: {
              ...this.store.state.power,
              down: { ...this.store.state.power.down, again: true },
            },
          });
          break;
        }
        void this.wake();
        break;
      case "sign-in":
      case "passkey-make":
        return new Promise((done, no) => {
          soon(a.do === "sign-in" && a.how === "pin" ? 200 : 1100, () => {
            if (a.do === "sign-in" && a.how === "pin" && a.pin !== "123456")
              no(new Error("That is not the PIN. In the demo it is 123456."));
            else done({});
          });
        });
      case "in": {
        const { gate: _, ...rest } = this.store.state;
        this.store.reset(rest);
        break;
      }
      case "stay": {
        const { sleeps: _, ...power } = this.store.state.power;
        this.set({ power });
        break;
      }
      case "set":
        if (a.key === "connect")
          return Promise.resolve({
            id: "bash <(curl -fsS https://dev.example.com/api/v1/connect/FAKE4M2)",
          });
        if (a.key === "sync")
          return new Promise((done) => {
            setTimeout(() => {
              done({});
            }, 1200 / this.rate);
          });
        break;
      case "doc-new": {
        const id = `new${String(Math.round(performance.now()))}`;
        this.docs.set(id, {
          id,
          title: "",
          repo: "",
          by: "you",
          changed: now(),
          comments: 0,
          pinned: false,
          top: [],
          blocks: [{ id: "n1", t: "h1", md: "" }],
          markdown: "",
          comments_: [],
          versions: [{ n: 1, by: "you", note: "First draft", at: now() }],
          sessions: [],
        });
        return Promise.resolve({ id });
      }
      case "doc-title":
        this.doc(a.doc, (d) => ({
          ...d,
          title: a.title,
          blocks: [{ id: "n1", t: "h1", md: a.title }],
        }));
        break;
      case "doc-edit":
        this.doc(a.doc, (d) => {
          const typed = parse(a.markdown);
          return {
            ...d,
            changed: now(),
            ...(d.blocks[0]?.id === a.block && typed.t === "h1" ? { title: typed.md } : {}),
            blocks: d.blocks.map((b) =>
              b.id !== a.block || b.t === "table" || b.t === "drawing" || b.t === "code"
                ? b
                : { ...typed, id: b.id },
            ),
          };
        });
        break;
      case "doc-check":
        this.block(a.doc, a.block, (b) => (b.t === "task" ? { ...b, done: a.done } : b));
        break;
      case "doc-pin":
        this.doc(a.doc, { pinned: a.pinned });
        break;
      case "doc-delete":
        this.doc(a.doc, { deleted: now() });
        break;
      case "doc-restore":
        this.doc(a.doc, ({ deleted: _, ...d }) => d);
        break;
      case "doc-version":
        this.doc(a.doc, (d) => ({
          ...d,
          blocks: version(a.version),
          versions: [
            ...d.versions,
            {
              n: d.versions.length + 1,
              by: "you",
              note: `Version ${String(a.version)} again`,
              at: now(),
            },
          ],
        }));
        break;
      case "comment":
        this.doc(a.doc, (d) => ({
          ...d,
          comments_: [
            ...d.comments_,
            {
              id: a.id,
              block: a.block,
              text: a.text,
              state: "draft",
              ...(a.words === undefined ? {} : { words: a.words }),
            },
          ],
        }));
        break;
      case "comment-drop":
        this.doc(a.doc, (d) => ({ ...d, comments_: d.comments_.filter((c) => c.id !== a.id) }));
        break;
      case "comment-reply":
        this.comment(a.doc, a.id, { state: "draft", reply: a.text });
        break;
      case "comments-send":
        this.doc(a.doc, (d) => ({
          ...d,
          comments_: d.comments_.map((c) => (c.state === "draft" ? { ...c, state: "sent" } : c)),
        }));
        break;
      case "pull":
        return new Promise((done) => {
          soon(this.slow, () => {
            this.pulled(a.repo, a.number, a.what);
            done({});
          });
        });
      case "run":
        return new Promise((done) => {
          soon(this.slow, () => {
            const had = this.runPages.get(a.id) ?? this.runOf(a.id, a.repo);
            const next =
              a.what === "cancel"
                ? { ...had, state: "stopping" as const }
                : {
                    ...run("queued", now(), a.id),
                    title: had.title,
                    repo: had.repo,
                    kind: had.kind,
                  };
            this.page(next);
            this.run(a.id, { state: next.state, began: now() });
            done({});
          });
        });
      default:
        break;
    }
    return Promise.resolve({});
  }

  private pulled(repo: string, n: number, what: string): void {
    const gone = { state: "merged" as const, ended: now() };
    switch (what) {
      case "merge":
      case "merge-anyway":
        this.pull(repo, n, gone);
        this.set({
          waits: (this.store.state.waits ?? []).filter(
            (w) => w.k !== "ready" || w.pull.number !== n,
          ),
        });
        // It leaves the list of open ones once its page had time to say so.
        setTimeout(() => {
          this.pulls = this.pulls.filter((p) => p.state !== "merged");
          this.tell("pulls?");
          for (const h of [...this.hears]) if (h.path === "pulls") this.answer(h);
        }, 400 / this.rate);
        break;
      case "close":
        this.pull(repo, n, { state: "closed", ended: now() });
        break;
      case "reopen":
        this.pull(repo, n, { state: "failing" });
        break;
      case "update":
      case "again":
        this.pull(repo, n, { state: "waiting" });
        break;
      default:
        break;
    }
  }

  /** What a sleep looks like from the page: upkeep, saving, stopped. */
  async sleep(ms = 5200): Promise<void> {
    const mine = (this.waking = {});
    const t0 = performance.now();
    const total = 3.4 * GIB;
    for (;;) {
      const p = Math.min(1, (performance.now() - t0) / ms);
      const save = Math.max(0, (p - 0.2) / 0.8);
      this.set({
        power: {
          state: "stopping",
          since: now(),
          down: {
            phase: p < 0.2 ? 0 : 1,
            part: p < 0.2 ? p / 0.2 : save,
            ...(p < 0.2 ? {} : { upkeep: 12_000 }),
            saved: save * total,
            total,
            left: (1 - save) * 45_000,
            again: this.store.state.power.down?.again ?? false,
          },
        },
      });
      if (p >= 1) break;
      await new Promise((r) => setTimeout(r, 60));
      if (this.waking !== mine) return;
    }
    const again = this.store.state.power.down?.again === true;
    this.set({ power: { state: "asleep", since: now() } });
    if (again) void this.wake();
  }

  /** A wake as the real one goes: five phases, and the repositories three at a time in the last. */
  async wake(speed = 1): Promise<void> {
    const plan = [
      { name: "devbox", commits: 2, a: 0.08, b: 0.4 },
      { name: "devrex", commits: 4, a: 0.12, b: 0.64 },
      { name: "dotfiles", commits: 0, a: 0.16, b: 0.32 },
      { name: "feed", commits: 1, a: 0.32, b: 0.72 },
      { name: "moi", commits: 3, a: 0.4, b: 0.93 },
      { name: "stellar", commits: 0, a: 0.64, b: 0.86 },
    ];
    const took = [3200, 6000, 4100, 2800, 5500];
    const start = now();
    const mine = (this.waking = {});
    const put = (phase: number, p: number): void => {
      this.set({
        power: {
          state: "waking",
          since: start,
          wake: {
            began: start,
            phase,
            part: p,
            took: took.slice(0, phase),
            usual: 22_000,
            repos: plan.map((r) => {
              const v =
                phase < 4 ? 0 : phase > 4 ? 1 : Math.min(1, Math.max(0, (p - r.a) / (r.b - r.a)));
              return {
                name: r.name,
                commits: r.commits,
                part: v,
                state: v >= 1 ? "ok" : v > 0 ? "get" : "wait",
              };
            }),
          },
        },
      });
    };
    for (let phase = 0; phase < 5; phase++) {
      const ms = (phase === 4 ? 2600 : 1040) / speed;
      const t0 = performance.now();
      for (;;) {
        const p = Math.min(1, (performance.now() - t0) / ms);
        put(phase, p);
        if (p >= 1) break;
        await new Promise((r) => setTimeout(r, 40));
        if (this.waking !== mine) return;
      }
    }
    put(5, 0);
    this.set({ power: { state: "awake", since: now() } });
  }
  private waking: object = {};

  chat(): () => void {
    return () => undefined;
  }

  terminal(session: string, sink: TerminalSink): TerminalLine {
    const lines = SCREENS[session] ?? AGENT_SCREEN;
    const stops: ReturnType<typeof setTimeout>[] = [];
    lines.forEach((l, i) =>
      stops.push(
        setTimeout(
          () => {
            sink.data(l + (i < lines.length - 1 ? "\r\n" : ""));
          },
          (200 + i * 110) / this.rate,
        ),
      ),
    );
    this.sinks.add(sink);
    return {
      write: (d) => {
        sink.data(
          d === "\r"
            ? `\r\n${G}~/code/devrex${X} `
            : d === "\u007f"
              ? "\b \b"
              : d.startsWith("\u001b")
                ? ""
                : d,
        );
      },
      resize: () => undefined,
      close: () => {
        for (const s of stops) clearTimeout(s);
        this.sinks.delete(sink);
      },
    };
  }
}

/** What an element that was typed is, by its first signs. */
function parse(text: string): Block & { md: string } {
  const m = /^(#{1,3} |- \[[ x]\] |- |> )?([\s\S]*)$/.exec(text);
  const [, mark = "", md = ""] = m ?? [];
  const id = "";
  if (mark === "# ") return { id, t: "h1", md };
  if (mark === "## ") return { id, t: "h2", md };
  if (mark === "### ") return { id, t: "h3", md };
  if (mark.startsWith("- [")) return { id, t: "task", md, done: mark.includes("x") };
  if (mark === "- ") return { id, t: "li", md };
  if (mark === "> ") return { id, t: "quote", md };
  return { id, t: "p", md };
}

const title = (text: string): string => {
  const first = (text.split("\n")[0] ?? "").replace(/\.$/, "");
  return first.length > 40 ? `${first.slice(0, 38)}…` : first;
};
/** A session that has only just begun. */
export const blank = (agent: Session["agent"], name: string, place: string): Session => ({
  id: `new${String(Math.round(performance.now()))}`,
  agent,
  title: name === "" ? "New session" : name,
  place,
  repo: place,
  state: "run",
  status: agent === "tm" ? "Idle" : "Starting",
  started: now(),
  activity: wave(9),
  docs: [],
  preview: [
    [
      ["starting in ~/work/", "dim"],
      [place, "dim"],
    ],
    [["▸", "ok"], [" reading the repo…"]],
    [[" "]],
  ],
});
/** The reader's Saved page, which most moments of a session are about. */
export const savedPage = (change: Partial<Session> = {}): Session => ({
  ...blank("cc", "Saved page", "reader"),
  id: "saved",
  started: START - 12 * M - 5 * S,
  status: "Working",
  ...change,
});
